//! The `Core` signature registry: what the compiler resolves a
//! `Core\Class::member(...)` call against.
//!
//! This file is the one source of every `Core` signature, and `nvs meta --json`
//! publishes it (`rule:core-api/field-wise-precedence`). A row here is a
//! *promise* — `nvs-types` seeds its own
//! signature table from [`CLASSES`], so a `Core` call goes through exactly the
//! arity check, the assignability check and the `ResolvedCall` recording a
//! user-declared static call already does, with no second code path.
//!
//! # Why a small type enum rather than a type spelling
//!
//! [`CoreTy`] is a closed enum, not a `&'static str` the compiler re-parses.
//! Two reasons, both structural: a spelling would put a second (partial)
//! parser for Novis's type grammar in the build, and a typo in it would be a
//! *runtime* surprise in `nvs check` rather than a compile error here. The
//! cost is that widening the registry to a type this enum cannot express —
//! a union, a nullable, a shape — is a change to this file rather than a
//! string edit, which is the correct amount of friction for something the
//! whole language resolves against.
//!
//! # What the enum covers
//!
//! Exactly what a registered signature writes, and [`CoreClass`] exactly the
//! *kind* of member those rows are — [`crate`]'s module doc is that claim's
//! home. Three things a reader
//! looks for in the enum are elsewhere on purpose: a **variadic** parameter is
//! [`CoreTy::Variadic`], read through [`CoreMethod::variadic`]; a class
//! **constant** is [`CoreConst`], a roster on [`CoreClass`] rather than a
//! [`CoreTy`] variant, since a constant has a value and no signature; and a
//! `Core`-owned **instance** is [`CoreTy::Instance`] plus
//! [`CoreClass::instance`] and [`CoreClass::slots`], with [`crate::instance`]
//! the value behind it. Widening the enum for a row it cannot state yet is a
//! change to this file, which is the friction the section above buys.
//!
//! # A `Core` enum is declared here too
//!
//! `Core` names enums as well as members — `Core\Arr::Order` is the first —
//! so [`ENUMS`] is a second roster beside
//! [`CLASSES`], and [`CoreTy::Enum`] refers to one by name. Its own doc
//! comment owns why the two are separate; what belongs here is that
//! `nvs_types::enums` seeds them into the *same* table a declared `enum` goes
//! into, so nothing downstream of that point can tell the two apart.
//!
//! # The options bag
//!
//! `rule:core-api/shape-rules` R2 makes a
//! trailing options shape (`{ step?: int }`) the form of *every* optioned
//! member. It is [`CoreTy::Options`], and the four properties below are what
//! it costs and what it buys — recorded here because the fork is the
//! expensive part, not the code:
//!
//! * **A bag is its own type, not an `rule:types/object-top` shape.** `nvs_types::ty::Ty`
//!   has an `Options` variant beside `Shape`, spellable only from here the
//!   way `TypeVar` already is. Reusing `Shape` would need an `optional` flag
//!   on its fields *and* a `?` in the surface type grammar, and would leave an
//!   unknown option accepted — `rule:types/shape-type`'s width subtyping allows an extra
//!   field on purpose, while a mistyped option name must be an error.
//! * **A bag is always last and always optional**, because every option is.
//!   Its `MethodSig::defaults` entry is a `ConstArg::Options(...)` carrying
//!   each option's own default, synthesized by `nvs_types::core_lib` from the
//!   type itself — so a row never states the bag twice, `MethodSig::required()`
//!   already excludes it, and the arity check needed no change at all.
//! * **A bag flattens at the ABI.** `nvs_ir::lower::lower_call_args` expands
//!   it into one argument per declared option, in the order [`CoreOption`]s
//!   are written here — the anonymous object's value where written, the option's
//!   default where not — so `nvs_core_arr_range` is an ordinary `args: [3]`
//!   helper and no runtime representation of a shape exists. The rejected
//!   alternative was building an `array<mixed>` per call: it allocates on the
//!   common path, and needs a `null`/empty spelling the IR does not have.
//! * **The cost is one restriction:** an options argument must be written as a
//!   anonymous object at the call site, or omitted — a diagnostic, never silence.
//!   That is exactly the set of programs that can run today, since
//!   `ExprKind::AnonObject` has no lowering of its own at all.
//!
//! A **required, positional** fixed-key shape parameter — `Core\Db::open`'s
//! `Db\Settings`, the first one written — generalises all four, and is
//! `rule:core-api/shape-parameter`'s
//! `CoreTy::Shape`: a list of *arms*, flattened by the same rule, one arm for
//! the ordinary case and two or more for a discriminated union. The bag keeps
//! its own variant rather than being folded into it, because the two differ in
//! *call-site rules* and not in checking — both intern to one type, so the
//! exact-key check, the flatten and `E0453`/`E0454` are written once.

/// `rule:security/unclassified-parameter-refuses-tainted`
/// 's qualifier classification, declared **per parameter** on the
/// `string`/`bytes` parameter it describes.
///
/// Not to be confused with the qualifier a *value* carries: `tainted` and
/// `secret` live on `nvs_types::ty::Ty` and describe an argument. This
/// describes what a member does with one, and on the `tainted` axis there are
/// exactly four answers. [`Self::Reveal`] is a fifth variant and not
/// a fifth answer: it is the `secret` axis's only mark, and § *How a `secret`
/// parameter is spelled* below is why it lives here rather than in a type.
///
/// **There is no default.** A parameter with no classification is spelled
/// [`CoreTy::Str`]/[`CoreTy::Bytes`] and *refuses* a qualified argument, which
/// is why [`Self::Contagious`] is a thing an author writes rather than a thing
/// an author gets by forgetting. `every_member_parameter_carries_a_qualifier_classification`
/// is what stops a member shipping unclassified at all.
///
/// # The rule a class is classified by
///
/// Written down once here rather than re-derived per class, because the
/// judgement is the same one every time and what it costs to get wrong is a
/// member that launders by accident:
///
/// * A member whose answer carries no byte of any argument — a `bool`, a
///   count, an ordering — is [`Self::Neutral`] in **every** parameter.
/// * Otherwise every `string`/`bytes` parameter is [`Self::Contagious`],
///   including one whose own bytes never appear in the answer:
///   `Core\Str::before`'s separator decides *which* slice comes back, and
///   laundering by influence is not something a member may do silently.
/// * `rule:core-api/shape-rules` R11's four grammars — a regex pattern, a `printf` template, a
///   CLDR date pattern and a `Core\Bytes::pack` format — are [`Self::Sink`]
///   wherever they are declared, by `rule:security/sink-predicate`'s own corollary.
/// * [`Self::Launder`] is the default of nothing. A member claims it, and its
///   doc comment names the sink it launders for.
///
/// # How a `secret` parameter is spelled
///
/// **With a mark, not with a type: [`Self::Reveal`]**, and only
/// `rule:core-classes/secret-reveal`'s `Core\Secret` members write it. That rule spells the member's signature
/// `reveal(secret string, string $reason): string` and leaves open how a row
/// says so; this is that decision, and it is recorded here rather than in a
/// rule because what it decides is how a *row* is written.
///
/// * **Not a [`CoreTy`].** That type is documented as what a signature writes and
///   not what the checker interns — `nvs_types::core_lib` lowers
///   [`CoreTy::Text`] to a plain interned `string` and carries the mark beside
///   it as `MethodSig::param_quals`, so every qualifier question a row asks is
///   already asked through [`Qual`]. A `CoreTy::Secret` would be the first
///   qualifier inside a type description, in exchange for one refusal nobody
///   wants: revealing a value that is not `secret` is the identity, so
///   refusing it costs a diagnostic and prevents no exposure.
/// * **Not a pair hard-coded in `nvs_types::expr::quals`.** The checker could
///   name `Core\Secret::reveal` and admit its argument by that name, and that
///   is the one shape AGENTS.md's ordering rules out: an invariant every
///   future contributor has to remember, held nowhere near the row it is
///   about.
/// * **A fifth mark rather than a second meaning for [`Self::Launder`].** The
///   two remove different qualifiers and must not share a spelling.
///   `Core\Regex::quote` launders `tainted` for the pattern sink; quoting a
///   `secret` value into a pattern exposes it exactly as much as not quoting
///   it did, so a `Launder` row that also admitted `secret` would leak at
///   every one of the sites that mark exists to make safe.
///
/// # How the `tainted` escape hatch is spelled
///
/// **With [`Self::Launder`], and with no sixth variant.**
/// `rule:security/launderers-are-sink-named`
/// 's `Core\Taint::assertTrusted(tainted string, string $reason): string` —
/// with its `bytes` row `assertTrustedBytes` — is the one launderer that names
/// no single sink, and
/// `rule:core-classes/db-capabilities` makes it the only way
/// through `Settings.host`, which has no launderer of its own — so it earns a
/// row, and it earns one before anything else it unblocks, because
/// `nvs_types::expr::args`' shape-field diagnostic already advises the call and
/// the name it advises resolves to nothing. Recorded here for the reason the
/// `secret` paragraph above is: what it decides is how a *row* is written.
///
/// * **Not a sixth variant.** A mark decides which qualifier a parameter
///   accepts and whether the answer carries it, and this member's effect is
///   [`Self::Launder`]'s exactly. A variant checking identically would be
///   `Launder` under a second spelling at every site that matches on one —
///   which is not what separates [`Self::Reveal`] from `Launder`, since those
///   two remove *different* qualifiers and the bullet above is why they may
///   not share one.
/// * **What is exceptional here is the contract, not the type rule**, and the
///   contract already has a home: [`Self::Launder`] obliges a doc comment
///   naming the sink it launders for, and this is the row whose doc comment
///   names all of them and argues once why that is allowed.
/// * **So the exception is held on the roster, not on the mark**, the way
///   [`Self::Reveal`]'s two-class roster is held rather than spelled — the
///   `tainted` twin of that test being that `Core\Taint` is the only class
///   whose `Launder` row names no one sink.
/// * **It answers a plain `string`, not a carrier**, by
///   `rule:security/launderer-answers-a-carrier`
///   's predicate: the transform is the identity, so it is idempotent, and
///   a value the developer has just sworn is trusted re-entering a sink is the
///   case that predicate exists to let pass.
// `Hash` because `nvs_types::ty::CoreShapeField` carries one — `rule:core-api/shape-flattens-at-the-abi`'s
// classification lands on the field, and a `Ty` is interned by hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Qual {
    /// A qualified argument yields a qualified result — the overwhelming
    /// majority.
    Contagious,
    /// This parameter's content becomes an instruction something executes, so
    /// it **refuses** a qualified argument. `rule:security/sink-predicate` is the predicate.
    Sink,
    /// The result never carries this argument's qualifier: a `bool`, a count,
    /// a hash of a secret.
    Neutral,
    /// This member removes the qualifier, and its doc comment names the sink
    /// it launders for — `Core\Regex::quote` launders for the pattern sink.
    Launder,
    /// The one mark on the `secret` axis: this parameter **accepts** a
    /// `secret` argument, and the answer does not carry the qualifier —
    /// `rule:core-classes/secret-reveal`'s named escape hatch, which is why the member alongside it
    /// takes a written `$reason`. [`Self::Launder`]'s twin one axis over, and
    /// **two classes may write it and no third**: `Core\Secret`, whose members
    /// are the escape hatch itself, and `Core\Password`, whose `hash` and
    /// `verify` are the one operation that takes a password and answers
    /// something that is deliberately not a password. Every other mark refuses
    /// `secret`, which is the whole of what makes a reveal greppable — and the
    /// roster being two long rather than one is checked, in `nvs-types`'
    /// `reveal_and_the_password_helpers_are_the_only_launderers_of_secret`.
    Reveal,
}

impl Qual {
    /// Whether two marks are the same one.
    ///
    /// The derived `PartialEq` answers this everywhere else; this exists
    /// because [`CoreTy::classification`] is a `const fn` and asks it while
    /// folding a union's arms together, where `==` is not available.
    const fn same_as(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Contagious, Self::Contagious)
                | (Self::Sink, Self::Sink)
                | (Self::Neutral, Self::Neutral)
                | (Self::Launder, Self::Launder)
                | (Self::Reveal, Self::Reveal)
        )
    }
}

/// One type in a `Core` member's signature.
///
/// Deliberately smaller than `nvs_types::ty::Ty`: this describes what the
/// *signature* writes, not what the checker interns. `nvs-types` lowers each of
/// these into its own interner, which is where qualifiers, unions and class
/// identity live.
// No `PartialEq`/`Eq`: [`Self::Options`] carries [`CoreOption`]s, which carry
// [`Const`]s, which carry an `f64` — and there is nothing here to compare
// anyway, since a registry row is matched structurally and interned into
// `nvs_types::ty::Ty` before any consumer asks whether two types are equal.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum CoreTy {
    /// `bool`
    Bool,
    /// `int`
    Int,
    /// `uint` — `rule:types/arithmetic`.
    Uint,
    /// `float`
    Float,
    /// `decimal` — `rule:types/decimal`'s
    /// scalar, which a signature writes wherever a member is exact over money:
    /// the `int|float|decimal` unions of `Core\Math` and the subject of
    /// `Core\Arr::sum`/`product`/`average`.
    ///
    /// A helper reads one out of its argument slot with
    /// `nvs_runtime::Value::as_decimal` and returns one with
    /// `Value::decimal` — it is a whole `Value` carrying `Tag::Decimal`, so
    /// nothing about the ABI changes for it (`nvs_runtime::decimal`).
    Decimal,
    /// `string`, **unclassified** — which in parameter position is not a
    /// default but a state: `rule:security/unclassified-parameter-refuses-tainted` makes it refuse a `tainted` argument.
    /// A classified `string` parameter is [`Self::Text`]. In return position
    /// this is the only spelling, because a classification describes what a
    /// member does with an argument.
    Str,
    /// `bytes` — `rule:types/bytes`. Unclassified, exactly as [`Self::Str`] is;
    /// [`Self::Blob`] is the classified spelling.
    Bytes,
    /// A `string` parameter carrying [`Qual`], `rule:security/unclassified-parameter-refuses-tainted`'s classification.
    ///
    /// A leaf variant rather than a wrapper around [`Self::Str`] on purpose:
    /// every walk over a [`CoreTy`] in this crate ends its `match` with a
    /// wildcard arm documented as "a variant that carries no nested type
    /// carries no variable either", and a wrapper would have quietly falsified
    /// that in seven places at once.
    Text(Qual),
    /// A `bytes` parameter carrying its classification — [`Self::Text`]'s twin.
    Blob(Qual),
    /// A `string` parameter whose text is a **file path**, carrying its
    /// classification — [`Self::Text`] with one more fact, which is
    /// [`ParamText::Path`]'s: `rule:programs/relative-paths-resolve-from-their-file`
    /// resolves a relative path given as a string literal here against the directory of the
    /// file that wrote it, and an editor offers file names at it.
    ///
    /// A mark on the type rather than a roster beside the rows, for
    /// [`Self::Entry`]'s reason: a member that takes a path gets the rule in
    /// the edit that writes its signature, and there is no second table to
    /// forget. It interns as plain `string`, exactly as [`Self::Text`] does, so
    /// nothing about what a caller may pass changes.
    Path(Qual),
    /// A `string` parameter whose text is a **program** — [`Self::Path`], except
    /// that a bare name such as `git` is left as written, because the runtime
    /// looks it up on `PATH` (`rule:security/process-exec-capability`). Every
    /// other relative literal is joined as a [`Self::Path`] one is.
    Program(Qual),
    /// A `string` parameter whose text is a **class name** — [`Self::Path`]'s
    /// twin for [`ParamText::ClassName`]. It changes nothing a checker or the
    /// runtime does; it is there so an editor can offer class names at it.
    ClassName(Qual),
    /// A **string with holes**, `string<K>` (`rule:types/string-holes`), as a
    /// parameter carrying its classification — `K` in
    /// `Core\Str::parts(string<K> $text)`, usually a [`Self::Var`] the argument
    /// binds.
    ///
    /// It interns as an untainted `string<K>`. A tainted argument is admitted
    /// by the classification exactly as at [`Self::Text`], and every walk over
    /// a nested type reads `K` through it.
    StringHoles(&'static CoreTy, Qual),
    /// A **property path**, `propertyPath<T>` (`rule:types/property-path`), as
    /// a parameter — `T` in `Core\Reflect::steps(propertyPath<T> $path)`,
    /// usually a [`Self::Var`] the argument binds.
    ///
    /// It carries no classification: a path's values are declared property
    /// names, so a path is never `tainted`. A member taking one is on
    /// [`PATH_GRAPH_MEMBERS`] when it needs the classes `T` reaches at run
    /// time.
    PropertyPath(&'static CoreTy),
    /// An **isolate entry** —
    /// `rule:security/isolate-shares-nothing`'s
    /// operand, written as a parameter.
    ///
    /// The published signature says `string` and a path is what the member reads. What
    /// this adds to [`Self::Text`] is the *other* accepted spelling: a static
    /// method written `Chat::run(...)`, which is a `callable`-typed expression
    /// and would be an ordinary mismatch at a `string` parameter. The two are
    /// told apart by how the operand is **written** and never by its type — a
    /// variable holding the callable that reference produces is refused — so
    /// the rule cannot be a parameter type at all, and this is a mark rather
    /// than a type. `nvs_types::expr::isolate`'s `check_entry` is its one home,
    /// at `spawn script` and at every row marked here alike, and
    /// [`entry_parameter`] is how it finds the argument.
    ///
    /// It therefore interns as `mixed`, exactly as `Core\Debug::dump`'s and
    /// `Core\Serialize::encode`'s parameters do for their own call-site rules:
    /// a declared type admitting one of the two shapes would report half the
    /// rule as a type mismatch before the rule ran, and a union admitting both
    /// would name `callable` as accepted in every message. The `string`
    /// comparison the checker still makes is `check_entry`'s own, which is why
    /// a `tainted` path is refused here with no cell to write [`Qual::Sink`]
    /// in — [`Self::classification`] answers `Sink` for it regardless, because
    /// every entry is one and a row has no way to say otherwise.
    Entry,
    /// `secret bytes` — `rule:security/secret-qualifier`
    /// 's qualifier written into a row's own signature, unclassified, and
    /// [`Self::SecretBlob`]'s twin exactly as [`Self::Bytes`] is
    /// [`Self::Blob`]'s.
    ///
    /// **The first spelling here that carries a qualifier rather than a
    /// classification, and the difference is the whole of what it buys.** A
    /// [`Qual`] says what a member *does with* an argument; this says what the
    /// value *is*. So it is the one of the two that means anything in return
    /// position: `Core\Crypto::generateKey(): secret bytes` hands back a key
    /// the checker will not let a program put in a plain `bytes`, which is a
    /// property no classification of an argument could have produced.
    ///
    /// In parameter position it is a *demand* rather than an admission.
    /// `nvs_types`' assignment relation widens a value onto either qualifier
    /// bit freely and narrows through neither, so a plain `bytes` argument is
    /// accepted here and a `secret bytes` one is too, and nothing is
    /// laundered on the way in — which is why [`crate::crypto`] writes no
    /// [`Qual::Reveal`] and the roster closed by `nvs_types`'
    /// `reveal_and_the_password_helpers_are_the_only_launderers_of_secret`
    /// stays two classes wide.
    ///
    /// [`crate::hash`]'s module doc recorded the gap this closes, and
    /// `Core\Hash::hmac`'s key is the parameter it named as wanting it first.
    SecretBytes,
    /// A `secret bytes` parameter carrying its `tainted`-axis classification —
    /// [`Self::SecretBytes`]'s twin, as [`Self::Blob`] is [`Self::Bytes`]'s.
    /// The two axes are independent, so a row that declares confidentiality
    /// still owes `rule:security/unclassified-parameter-refuses-tainted`'s separate answer about where the value came
    /// from.
    SecretBlob(Qual),
    /// `secret string`, **unclassified** — [`Self::SecretBytes`] on the text
    /// base, and the spelling a *return* takes.
    ///
    /// A [`Qual`] on a parameter says what the member does with that argument,
    /// so the strongest thing a classified spelling can produce is
    /// [`Qual::Contagious`]'s conditional. A member answering this one promises
    /// confidentiality outright — `Core\Cache\Store::getSecret` is the row that
    /// needs it, and what comes back out of a sealed entry is `secret` whatever
    /// the `string` that went in was typed as. [`Self::TaintedStr`] is the same
    /// promise one axis over, and its docs work the reasoning through.
    SecretStr,
    /// `secret string` — [`Self::SecretBlob`] on the text base, and a *demand*
    /// in parameter position for that variant's reason: `nvs_types`'
    /// assignment relation widens onto a qualifier bit and narrows through
    /// none, so a plain `string` argument reaches this parameter and a `secret
    /// string` one does too, with nothing laundered either way.
    ///
    /// The argument that has nowhere else to go is a **password**, which is
    /// `secret` where a key is: `Core\Crypto::deriveKey` takes one and answers
    /// [`Self::SecretBytes`], carrying no octet of it either way.
    /// [`Qual::Reveal`] is the only other spelling that admits a `secret` text,
    /// and that roster is closed at two classes because the mark *removes* the
    /// qualifier — a derivation removes nothing, so the parameter says what the
    /// value **is** rather than what the member is allowed to do to it.
    SecretText(Qual),
    /// `tainted string` — `rule:security/tainted-qualifier`'s
    /// qualifier written into a row's own signature, and
    /// [`Self::SecretBytes`]'s opposite number on the other axis.
    ///
    /// **Return position, where it is a promise rather than an admission.**
    /// A [`Qual`] on a parameter says what the member does with *that
    /// argument*, so the strongest thing it can produce is
    /// [`Qual::Contagious`]'s conditional — a qualified argument yields a
    /// qualified result, and a plain one yields a plain one. That is not what
    /// `rule:security/verification-does-not-launder`
    /// asks for. Claims out of a verified JWT are `tainted` *whatever the
    /// token's own type was*, because a signature proves origin and not safety
    /// for any sink, and a token written as a literal in a test is no safer
    /// than one off the wire. Only a spelling that says what the value **is**
    /// can state that, which is why this variant exists and why
    /// [`Self::Text`] could not have been stretched to cover it.
    ///
    /// It nests: `Core\Jwt::verify`'s answer is
    /// `CoreTy::Array(&CoreTy::TaintedStr)`, one `tainted string` per claim,
    /// which is the only shape that keeps the qualifier on the value a program
    /// actually reaches — there is no `tainted array<T>` in `nvs_types`,
    /// because the qualifier axes are defined over `string` and `bytes` alone.
    ///
    /// In parameter position it means what [`Self::Str`] means and adds
    /// nothing, for the reason [`Self::SecretBytes`] gives: `nvs_types`'
    /// assignment relation widens onto a qualifier bit and narrows through
    /// none, so a row that wrote it there would be documenting a demand no
    /// caller can fail to meet.
    TaintedStr,
    /// `tainted bytes` — [`Self::TaintedStr`] on the other of `rule:types/bytes`'s two
    /// octet types, and return position only for that variant's reason.
    ///
    /// The row that needs it is `Core\Request::bodyStream`, whose element type
    /// this is: a chunk of a request body is exactly as untrusted as the whole
    /// of it, so a member that answered a plain `bytes` would be a launderer —
    /// `body()` writes [`Self::TaintedStr`] over the same octets, and two
    /// readings of one body that disagree about the mark is the one shape
    /// `rule:security/tainted-qualifier`
    /// cannot survive. Its home in the checker is `nvs_types`' `Ty::TaintedBytes`,
    /// which already existed because the language can write the type.
    TaintedBytes,
    /// `secret tainted string` — both qualifiers at once, and the one row that
    /// needs it is `Core\Cli::askSecret`.
    ///
    /// [`Self::SecretBytes`] and [`Self::TaintedStr`] are the two axes
    /// separately, and this is neither's generalisation: a password typed at a
    /// prompt is confidential *and* came from outside, so
    /// `rule:security/secret-qualifier`'s
    /// five sinks refuse it and
    /// `rule:security/tainted-qualifier`'s
    /// launderers are still what let it reach one. Dropping either half would
    /// be a claim the prompt cannot make —
    /// `rule:tooling/a-prompt-is-a-core-member`
    /// writes the return type with both words for that reason.
    ///
    /// Return position for `Core\Cli::askSecret`, and **options-bag position** for
    /// `Core\Http\Client`'s body keys, which is where the two words earn
    /// something an ordinary parameter cannot get from them. At an ordinary
    /// parameter a [`Qual`] already decides what the slot admits, so this
    /// spelling would demand what `nvs_types`' assignment relation grants
    /// anyway ([`Self::SecretBytes`]'s docs work that through). Inside a bag
    /// there is no mark to read — `nvs_types::core_lib`'s `qual_of` answers
    /// `None` for an option, and `None` refuses a qualified argument exactly as
    /// [`Qual::Sink`] does — so the **type** is the whole of what says a request
    /// body may carry a credential or something a user sent
    /// (`rule:http-server/an-outbound-request-carries-one-body`).
    SecretTaintedStr,
    /// `secret tainted bytes` — [`Self::SecretTaintedStr`] on the other of
    /// `rule:types/bytes`'s two octet types, and it exists for the same slot:
    /// `Core\Http\Client`'s `body` takes octets as readily as text, and a key
    /// out of `Core\Crypto` or a payload off a request reaches it unlaundered.
    SecretTaintedBytes,
    /// `void`, return position only.
    Void,
    /// `mixed` — `rule:types/grammar`'s one unchecked position.
    Mixed,
    /// `object` — the top of the instance half of the lattice, which
    /// `nvs_types::expr::is_assignable` satisfies with a class instance and a
    /// shape and with nothing else.
    ///
    /// **Not [`Self::Mixed`] with a check in the body.** A member that takes a
    /// structured value takes one that *is* structured, so `Core\Jwt::signObject`
    /// refuses an `int` where the call is written rather than where the token
    /// would have been assembled. The unchecked position is for a member whose
    /// subject is genuinely any value — `Core\Json::encode`'s — and spelling a
    /// structured parameter that way moves a refusal from the checker to a
    /// throw the caller has to catch.
    ///
    /// It carries no classification for the reason it needs none: the
    /// `tainted`/`secret` axes are written on `string` and `bytes`, and an
    /// object is neither. `rule:security/tainted-qualifier` distributes
    /// `tainted {…}` onto the shape's own text fields while checking, so a
    /// claims shape built out of a request reaches this parameter as the
    /// unqualified shape type it already is — and each field keeps the
    /// qualifier it was given.
    Object,
    /// `array<T>`, whose element type is the wrapped one. As a parameter it
    /// carries a classification only when the element is
    /// `Text(Qual::Contagious)` — [`Self::classification`] owns why.
    Array(&'static CoreTy),
    /// `callable` — `rule:types/callable-is-the-only-function-type`'s one function type,
    /// and the **top** of `rule:types/callable-signature`'s lattice: it says
    /// nothing about the parameters or the result of the callable that
    /// satisfies it, so a call through one is checked argument by argument at
    /// run time by `nvs_runtime::call_callable`, at the cost
    /// `rule:types/unions-and-mixed` gives `mixed`.
    ///
    /// A row writes this where the value is **not a callback the member
    /// calls**: `Core\Attributes::get`'s `$target` is a reference to a
    /// declaration, and what it names has whatever signature it was declared
    /// with, and `Core\Router::url`'s `$route` is the method a route is
    /// declared on. It also stands in a [`CoreOption`], which has had no pass
    /// of its own yet. Those are the two places, and
    /// `every_callback_parameter_declares_its_signature` names them — every
    /// callback a member *invokes* writes [`Self::CallableSig`] instead, so
    /// what it is handed and what it must answer are checked where the call is
    /// written.
    Callable,
    /// A **method reference** — `Mailer::send` written bare at the call site,
    /// which is `rule:testing/interaction-after-the-fact`'s compile-checked
    /// name of a method rather than any value a program can hold.
    ///
    /// The whole of what it is at run time is the method's own name as a
    /// `string`: `nvs_types::core_lib` lowers it to that, and the checker folds
    /// the reference to the name where it is written, so the helper reading it
    /// is handed a `Tag::Str` and nothing about the ABI changes for it.
    ///
    /// **This variant is the only place the spelling is admitted.** A
    /// `Class::name` that names a method rather than a constant is an undefined
    /// constant everywhere else, and stays one: `nvs_types::expr::members`
    /// admits it at exactly the argument positions a row writes this at, which
    /// is what keeps "a method as a value" out of the language while letting a
    /// test name the method it is asserting about.
    MethodRef,
    /// A **shape whose every field is a callable**, plus the name of the type
    /// variable the shape of those callables' *results* binds — `S` in
    /// `Core\Task::all({...}): S`.
    ///
    /// `rule:concurrency/all-answers-a-typed-shape` makes `Task::all`'s answer
    /// a shape with the argument's own field names, each field typed as *that
    /// field's* callable returns — which is the whole reason the member is
    /// worth having, since the uniform alternative answers `array<mixed>` and
    /// every call site then pays a cast. No writable type says that, because
    /// the field names belong to the call site rather than to this row.
    ///
    /// **An ordinary type, unlike the binding sites this replaced.** What it
    /// accepts is `nvs_types::expr::assign`'s assignability relation and what
    /// it binds is `nvs_types::generics::bind`'s own walk over the argument's
    /// fields, so a mismatch is the mismatch every other parameter reports and
    /// a variable holding the shape is as good as a literal —
    /// `rule:types/callable-signature` is what put the field's result type
    /// within a type's reach. A field declaring bare `callable` binds `mixed`
    /// for that field alone.
    ///
    /// **Parameter position only, and never nested.** The variable it binds is
    /// read back by the return type, so it means nothing inside a
    /// [`Self::Array`], a [`Self::Union`], a [`CoreOption`] or a return type —
    /// `a_shape_of_callables_is_only_ever_a_whole_parameter` holds that.
    ShapeOfCallables(&'static str),
    /// A **written callback signature** — `callable(T, string): U` in
    /// `Core\Arr::map(array<T> $a, callable(T, string): U $fn): array<U>`: the
    /// parameter types the member hands the callback, left to right, and the
    /// return type `rule:types/callable-signature` makes mandatory.
    ///
    /// An ordinary *type*, which is what separates it from the two binding
    /// sites above it. It says what a callback receives, so the checker
    /// answers where the call is written what
    /// [`Self::Callable`] leaves to `nvs_runtime::call_callable`'s per-argument
    /// tag test, and `nvs_types::expr::calls`' `check_anon_fn` fills an
    /// unannotated `fn($u) => …`'s parameter from it —
    /// `rule:types/anonymous-function-parameter-inference`.
    ///
    /// **It nests, and a variable inside it is the member's own.** `T` here is
    /// bound by whatever argument position writes it — the subject's
    /// `array<T>` for `map` — because `nvs_types::core_lib` lowers this to
    /// `Ty::CallableSig` and `nvs_types::generics` rewrites that field-wise
    /// rather than collapsing it. That is what makes the expected type a
    /// anonymous function is checked against the *substituted* one, and `$u` a
    /// `User` rather than a `T`.
    CallableSig(&'static [CoreTy], &'static CoreTy),
    /// A type *variable*, named — `T` in `count(array<T> $a): uint`.
    ///
    /// The rule this exists for: `T` is a type variable, and the stdlib is
    /// parametric where user code is not. A
    /// variable is bound by unifying the declared parameter types against the
    /// call's actual argument types and then substituted through the whole
    /// signature; `nvs_types` owns both halves. Nothing user-written can
    /// declare one, which is `rule:attributes/call-site-type-argument`'s rule
    /// that type variables stay compiler-owned.
    Var(&'static str),
    /// An array's key as a `string`, where a member hands one back or to its
    /// callback: `Core\Arr::keys`' entries and the `$key` of `Core\Arr::map`'s
    /// callback.
    ///
    /// **It is `tainted string` when the array came from outside**, by
    /// `rule:security/taint-propagation`'s rule for a `foreach` key. An array's
    /// type says nothing of its keys, so a plain `string` here would hand
    /// `queryArray()`'s keys back clean. `nvs_types` interns this as the type
    /// variable [`KEY_VAR`] and binds it at each call, before any callback is
    /// checked: to `tainted string` when an argument's keys can come from
    /// outside, and to `string` otherwise. Spelled `string`, because that is
    /// what a program writes and reads.
    Key,
    /// A [`Self::Var`] with an **upper bound** — `T` in
    /// `Core\Math::abs(T $n): T` where `T` must fit `int|float|decimal`.
    ///
    /// Bound from the argument exactly as [`Self::Var`] is, so `abs` of an
    /// `int` is an `int`. What it adds is the check [`Self::Var`] cannot make:
    /// an argument whose type does not fit the bound is refused where the call
    /// is written, with the same mismatch a parameter declared as the bound
    /// would report, and a variable the call leaves unbound is the bound
    /// rather than `mixed`. `nvs_types::core_lib` interns it as the plain
    /// variable and records the bound in `RareSig::type_bounds`, which
    /// `nvs_types::expr::args`' `check_generic_args` reads after binding.
    ///
    /// Spelled as its name, as [`Self::Var`] is, so a signature reads
    /// `abs(T $n): T` and the parameter's doc names the accepted types. Only a
    /// whole parameter writes it ([`CoreMethod::bounded`]); the return type
    /// writes the same name as a plain [`Self::Var`].
    Bounded(&'static str, &'static CoreTy),
    /// A type variable bound from the type argument **written at the call
    /// site**, named — `T` in `decodeAs<T>(string $json): T`.
    ///
    /// The same `nvs_types::ty::Ty::TypeVar` as [`Self::Var`] once lowered,
    /// and the same substitution afterwards; what differs is where the binding
    /// comes from. [`Self::Var`] is *inferred* from an argument's type, which
    /// only works where some parameter position holds the answer —
    /// `Core\Json::decodeAs`'s `T` appears in no parameter at all, so the call
    /// site has to say it. `rule:attributes/call-site-type-argument` names the
    /// explicit call-site type argument as one of the two things user code
    /// gets from the compiler-owned `<T>` machinery.
    ///
    /// **A member's written parameters are these variants, in first-appearance
    /// order over `params` then `return_ty`** — [`CoreMethod::written`] is the
    /// one place that traversal happens, so the order a call site's arguments
    /// bind in cannot drift from the order the row declares them. A member
    /// mixing this with [`Self::Var`] is legal and each half binds from its own
    /// side; a member with none refuses a written type-argument list outright
    /// (`E_TYPE_ARGS_NOT_GENERIC`), which is what keeps an *inferred* variable
    /// from gaining a second, unchecked spelling.
    Written(&'static str),
    /// [`Self::Written`] for a type argument that names a `callable(...)` type
    /// returning the second field — `Core\Program::classes<T, C>`'s `C`,
    /// whose every row's `create(...)` takes `C`'s parameters and returns a `T`.
    ///
    /// Spelled and interned exactly as [`Self::Written`] is, by its name. The
    /// return type is here for [`CoreMethod::written`]'s order alone: it is
    /// walked *before* the name, so a `T` that appears nowhere else in the row
    /// still binds first. The checker that answers the member enforces the
    /// constraint itself, because the registry has no way to state one.
    WrittenReturning(&'static str, &'static CoreTy),
    /// `A|B|...` — `rule:types/grammar`'s union, at least two members.
    ///
    /// Legal in **either** direction. A helper's argument slot is a whole
    /// `nvs_runtime::Value` whose tag `nvs-codegen` writes from the argument's
    /// own representation, so a union parameter needs no IR type of its own
    /// and the body decodes by tag; a union *return* lands in the same 16-byte
    /// value, read back as `nvs_ir::ty::Ty::Tagged` — that variant's own doc
    /// comment owns the representation and what it spends.
    ///
    /// **An option's type, and a null arm decides which constant its omission
    /// passes.** `CoreTy::Options` flattens a bag into one ABI argument per
    /// option and an omitted option passes a [`Const`], which has no
    /// union-shaped spelling — so a union admitting no `null` defaults to
    /// [`Const::Null`], read back by the helper as "not given" exactly as it
    /// already is for the `{ by?: callable }` an option cannot otherwise spell,
    /// and a union with a [`Self::Nullable`] member defaults to
    /// [`Const::NeverWritten`] instead, so "omitted" and `{ a: null }` stay two
    /// arguments (`rule:core-api/omission-is-not-a-written-null`).
    /// `Core\Validate::isIp`'s `{ version?: 4|6 }` was the row that wanted a
    /// union here first — [`crate::validate`]'s docs say why the alternative
    /// was worse — and `Core\Arr::column`'s `{ indexBy?: int|string }` is the
    /// one that showed the restriction was about `null` rather than about
    /// literals. `a_nullable_option_omits_as_the_never_written_marker` holds
    /// the pairing.
    ///
    /// **Its classification is the one its arms declare.** A union is the one
    /// parameter spelling with no cell of its own, so [`Self::classification`]
    /// folds its members: the marks the arms carry, where they agree, are the
    /// parameter's — `Core\Regex`'s `Pattern|string` is
    /// `rule:security/regex-pattern-is-a-sink`'s sink because its text arm is
    /// written [`Qual::Sink`], and `Core\Compress`'s `bytes|string` is
    /// [`Qual::Contagious`] because both of its arms are. A union whose arms
    /// disagree, or whose text arm is an unclassified spelling, carries no
    /// classification and so refuses a qualified argument
    /// (`rule:security/unclassified-parameter-refuses-tainted`). A mark
    /// therefore goes on the arm that can hold it, which is also where a union
    /// wanting [`Qual::Launder`] writes one.
    Union(&'static [CoreTy]),
    /// **One `int` literal** — `rule:types/single-value-types`'s integer atom, whose only use is inside a [`Self::Union`] that
    /// spells out a closed set of numbers.
    ///
    /// The same relationship to [`Self::Int`] that [`Self::EnumCase`] has to
    /// [`Self::Enum`], and it exists for the same reason at a different place:
    /// `Core\Validate` writes `isIp(string $s, { version?: 4|6 })`, and the point of
    /// that spelling is that `{ version: 5 }` does not compile. `int` would not
    /// say that, and a `Core\IpVersion` enum would say it by adding a name to
    /// the surface — which is precisely what leaving out `isIpV4`/`isIpV6`
    /// avoids.
    ///
    /// Never a whole parameter or a bare option type, for [`Self::EnumCase`]'s
    /// reason: a position admitting exactly one number admits no choice, and
    /// would be an argument the caller writes and the member could assume.
    /// `a_single_value_type_only_appears_inside_a_union` holds that.
    SingleValueInt(i64),
    /// `?T` — `rule:expressions/nullable-conversion`'s
    /// nullable, which the registry writes at every member that
    /// answers "absent" (`Core\Arr::first`, `Str::indexOf`, `Path::extension`
    /// — `rule:core-api/shape-rules` R5 makes it the *only* absence spelling).
    ///
    /// A variant of its own rather than a [`Self::Union`] with a `Null`
    /// member, because that is what a signature writes and because there is no
    /// other position a bare `null` type would be legal in. It interns as
    /// exactly `Union([Null, T])` all the same — the checker has no separate
    /// nullable type — so it inherits everything the union arm above says,
    /// including the `Ty::Tagged` representation the value comes back in.
    ///
    /// **Never wraps a nullable or a `void`**: `??T` is `?T` and the interner
    /// would silently collapse it, while `?void` is not a type at all.
    /// `a_nullable_wraps_something_that_can_be_null` holds both.
    Nullable(&'static CoreTy),
    /// A `Core`-owned enum, named by its fully-qualified name — `Core\Arr::Order`
    /// in `sort(array<T> $a, { order?: Order, ... })`.
    ///
    /// The name is resolved against [`ENUMS`], not against the compiled
    /// program: an enum a `Core` signature names is part of `Core`'s
    /// surface exactly as a member is, so it is declared here and seeded into
    /// the checker's enum table alongside the user's own — see
    /// [`ENUMS`] for why that is one table rather than two.
    ///
    /// Carries no backing type. `rule:enums/one-backing-type` makes `int` the default and
    /// there is no reason for a `Core` enum to be anything else: nothing
    /// stores one, so the only thing a `uint` backing could buy is a case
    /// past `i64::MAX`.
    Enum(&'static str),
    /// **One case** of a `Core`-owned enum, named by that enum and the case —
    /// `rule:types/enum-case-type`'s narrowed type, whose only use is inside a [`Self::Union`] that
    /// spells out a closed subset.
    ///
    /// `Core\Hash::hmac`'s third parameter is the reason it exists. That
    /// parameter is `StrongDigest`, the closed subset that the HMAC and
    /// signature members declare, so that
    /// `Hash::hmac($m, $k, Digest::Md5)` is a compile error naming the reason.
    /// A *second enum* would not say that: `Core\StrongDigest::Sha256` would
    /// be a different type from `Core\Hash::Digest::Sha256`, and no value could be
    /// passed to both `of` and `hmac`. A union of case types is the shape
    /// `rule:types/enum-case-type` already gives that idea, and the checker already places an
    /// enum-case expression against it — `nvs_types::expr::literals`'
    /// `placed_literal` looks inside a union, so `Digest::Sha256` narrows to
    /// its case type and `Digest::Md5` stays the whole enum and fails to
    /// assign.
    ///
    /// Never a whole parameter on its own: a position that admits exactly one
    /// case admits no choice at all, and would be an argument the caller has
    /// to write and the member could have assumed.
    /// `an_enum_case_type_only_appears_inside_a_union` holds that.
    EnumCase(&'static str, &'static str),
    /// An **instance** of a `Core`-owned class, named by its fully-qualified
    /// name — `Core\Regex\Match` in `match(string $s, string $p): ?Match`.
    ///
    /// The name is resolved against [`CLASSES`] exactly as [`Self::Enum`]'s is
    /// against [`ENUMS`]: the class is part of `Core`'s surface, so it is
    /// declared here and seeded into the checker's signature table, where it
    /// becomes an ordinary class type. Nothing downstream of that point can
    /// tell it from a user-declared class — the checker resolves a method on
    /// it through `resolve_method`, and `nvs-ir` lowers a value of it to
    /// `Ty::Object`.
    ///
    /// What makes it *`Core`*-owned is the two things [`CoreClass::slots`] and
    /// [`CoreClass::instance`] state: the instance's field slots are
    /// `nvs-stdlib`'s to lay out rather than a program's to declare, and every
    /// method on it is a native helper reached with the receiver in argument
    /// slot 0. So there is no constructor, no property and no subclass — a
    /// program can only receive one from a member that returns it.
    Instance(&'static str),
    /// An instance of a **generic** `Core`-owned class at the arguments
    /// written here — `Core\Db\Rows<Core\Db\Row>`, which is what
    /// `Core\Db\Connection::query` answers with.
    ///
    /// [`Self::Instance`] cannot spell this, and the reason is in its own
    /// docs: a generic class reached through that variant interns at the
    /// class's *own* type variables. That is right for `Core\ObjectSet::union`,
    /// where the receiver's arguments are substituted back in, and wrong for a
    /// member that produces one out of nothing — `query` has no
    /// `Core\Db\Rows` receiver to take a `T` from, so answering the bare class
    /// would leave `$rows->first()` typed at a variable nothing ever binds.
    ///
    /// The arguments are positional against the class's [`GENERIC_CLASSES`]
    /// row, which `every_instance_type_names_a_registered_class` checks the
    /// count against, and each is an ordinary [`CoreTy`] — including a
    /// [`Self::Written`] one, which is how `queryAs<T>` answers `Rows<T>` at
    /// the type its call site wrote. [`CoreMethod::written`] descends in here
    /// for exactly that reason: a `T` invisible to it would make the call
    /// non-generic and the `<T>` a syntax error.
    InstanceAt(&'static str, &'static [CoreTy]),
    /// **Whatever `foreach` accepts**, over the element type wrapped:
    /// `rule:iteration/foreach-subjects`'s
    /// three shapes at once, interned as the union
    /// `array<T>|Iterable<T>|Iterator<T>`. `Core\Arr::from`'s row is the first
    /// to write one, and the `Core\ObjectMap`/`ObjectSet`/`Heap` collections are the next.
    ///
    /// **A plain `array<T>` satisfies it, and the registry row is written that
    /// way.** `rule:iteration/foreach-subjects` fixes the set of things that can be iterated at
    /// exactly three, so a member asking for "a sequence" that accepted only
    /// two of them would refuse `Core\Arr::from($array)` — the commonest
    /// argument, and the one PHP's own `iterator_to_array` has accepted since
    /// 8.2. The alternative was a second, narrower notion of iterability
    /// living in the registry, which is the drift AGENTS.md's one-home rule
    /// exists to prevent: this variant *is* that rule's list, and a fourth shape
    /// added there would be added here.
    ///
    /// **A helper reads one by tag, and never as a pre-drained array.** The
    /// interned union gives the parameter `nvs_ir::ty::Ty::Tagged`, so the
    /// argument slot holds a whole 16-byte `nvs_runtime::Value`: `Tag::Array`
    /// is an `NvsArray` the helper walks directly, and `Tag::Obj` is a cursor
    /// it *drives* — `iterate()` first when the value reaches `Iterable<T>`,
    /// then `advance()`/`current()` — through the class descriptor's own
    /// method table, exactly as `nvs_runtime::call_callable` already reaches a
    /// callable's `invoke`. Every one of those members is bodiless
    /// (`nvs_types::iter_lib`), so that name lookup *is* the dispatch a
    /// `foreach` over the same value performs. Materialising the sequence into
    /// an array in the IR before the call was the rejected alternative: it
    /// allocates a second copy of every array argument, and it would drain an
    /// unbounded generator before `Core\Arr::from`'s `{ limit: n }` — the
    /// only guard against exactly that — could stop it.
    ///
    /// **Parameter position only.** A member *returning* a sequence would be
    /// answering with a union whose object half a program can only consume by
    /// `foreach`, and no registry row does: every row that produces a collection
    /// produces an `array<T>` or a named [`Self::Instance`].
    Iterated(&'static CoreTy),
    /// `...$rest` — a **variadic** tail, wrapping the type *each* trailing
    /// argument is checked against (`mixed` in
    /// `format(string $template, mixed ...$arguments)`).
    ///
    /// Only ever the **last** entry of [`CoreMethod::params`], never beside a
    /// [`Self::Options`] bag, and never nested: `a_variadic_tail_is_last_and_alone`
    /// holds all three. The bag exclusion is not a limitation of the ABI but
    /// of the *call site* — a trailing `{…}` written after a variadic tail is
    /// ambiguous between "one more argument" and "the bag", and `rule:core-api/shape-rules` R20
    /// leaves no room for a rule that guesses.
    ///
    /// **One ABI argument, not one per written argument.** A helper's
    /// `args: [N]` is a fixed arity, so `nvs_ir::lower::lower_call_args`
    /// collects every argument from this position onward into a fresh
    /// `array<T>` — keys `"0"`, `"1"`, … — and passes that single value. So
    /// `format` is an ordinary `args: [2]` helper whose second slot is a
    /// `Tag::Array`, and the body iterates it the way
    /// [`crate::str`]'s `join` iterates its subject. The rejected alternative
    /// was a second calling convention carrying a count: it would put a
    /// variable-arity path into `nvs-codegen`'s helper emission for one member
    /// shape, and buy only the allocation this spends.
    ///
    /// It carries no default and never appears in [`CoreMethod::defaults`]:
    /// zero trailing arguments is already what an empty array means, so
    /// `MethodSig::required()` stops one short of the parameter list for a
    /// variadic signature.
    Variadic(&'static CoreTy),
    /// `rule:core-api/shape-rules` R2's trailing options shape — `{ step?: int }`, one
    /// [`CoreOption`] per declared option, in the order the ABI passes them.
    /// See this module's own docs for why it is its own type rather than a
    /// [`CoreTy`] wrapping an `rule:types/object-top` shape.
    ///
    /// Only ever the **last** entry of [`CoreMethod::params`], and never
    /// listed in [`CoreMethod::defaults`] or in [`CoreMethod::names`]: every
    /// option has a default of its own, so the bag itself is optional by
    /// construction rather than by declaration, and its callable name is
    /// [`OPTIONS_NAME`] for every member that has one.
    /// `an_options_bag_is_last_and_never_empty` holds both.
    Options(&'static [CoreOption]),
    /// `rule:core-api/shape-parameter`'s
    /// fixed-key shape parameter — `Core\Db::open`'s `Db\Settings`, the first
    /// one written. The outer slice is the **arms** and is never
    /// empty: one arm is a plain fixed-key shape, two or more a discriminated
    /// union whose separator falls out of the arms being pairwise disjoint
    /// (`a_shapes_arms_are_pairwise_disjoint`) rather than out of a field
    /// declared to be the discriminant.
    ///
    /// **The union is a property of this one type rather than a
    /// [`Self::Union`] of two shapes**, because `nvs_types::ty::Ty`'s union is
    /// sorted by member `TypeId` while a shape's field order *is* the ABI, so
    /// the interner would reorder the arms underneath it — and because a union
    /// of a shape and an `int` would be a type with no ABI at all and nothing
    /// to refuse it.
    ///
    /// **A whole parameter, never nested**: never a member of a
    /// [`Self::Union`], never a [`CoreOption`]'s or a [`CoreField`]'s own
    /// type, never inside a [`Self::Nullable`], a [`Self::Array`] or a
    /// [`Self::Variadic`]. `a_shape_is_only_ever_a_whole_parameter` holds it,
    /// the way `a_shape_of_callables_is_only_ever_a_whole_parameter` already
    /// holds [`Self::ShapeOfCallables`]'s.
    ///
    /// Unlike a [`Self::Options`] bag it is an **ordinary parameter in every
    /// other respect**: it sits at its own position in [`CoreMethod::params`]
    /// with a name in [`CoreMethod::names`], and carries a
    /// [`CoreMethod::defaults`] entry only if it is itself optional. The bag
    /// keeps its own variant rather than being folded into this one because
    /// the two differ in call-site rules and not in checking.
    ///
    /// It flattens at the call site into one ABI argument per field of the
    /// **arms merged in order, deduplicated by name** (`rule:core-api/shape-flattens-at-the-abi`) — so no
    /// runtime representation of a shape appears anywhere, and `open`'s helper
    /// is an ordinary `args: [12]`.
    Shape(&'static [&'static [CoreField]]),
    /// A `Core` **type alias** at one member's parameter: the alias's full
    /// name, `Core\Bytes::Source`, and the type this parameter takes under it.
    ///
    /// The wrapped type is the member's own, not [`CoreAlias::ty`], because a
    /// parameter's qualifier mark is written on its arms (a union folds its
    /// mark from them, [`Self::Union`]). One member reads a source's bytes
    /// into its result and another only looks at them, so each writes its own
    /// marks under the one name. The wrapped type takes what the alias's own
    /// type takes, with the member's marks in place of the alias's qualifiers.
    ///
    /// It is transparent: it interns exactly as the wrapped type does, and
    /// the name is only what a message, a hover, a card and the website show.
    /// [`ALIASES`] declares each one.
    Alias(&'static str, &'static CoreTy),
    /// A value parameter whose argument the member hands to a method or a
    /// property it picks by name when the program runs, such as
    /// `Core\Reflect\ClassInfo::set`'s `$value`. The wrapped type is what it
    /// takes, and it interns exactly as that type does.
    ///
    /// The mark is [`ParamText::Dispatched`], and the checker reads it there:
    /// the argument may not carry `tainted`, `secret` or text out of `mixed`,
    /// since the run time checks the value's representation and never its
    /// qualifier (`rule:types/erased-member-access`). A literal argument is
    /// judged by its elements' types, because each element is a value of its
    /// own.
    Dispatched(&'static CoreTy),
    /// A position whose values the member turns into the keys of the array it
    /// returns, such as `Core\Arr::flip`'s elements or `Core\Arr::mapKeys`'s
    /// callback result. The wrapped type is what it takes, and it interns
    /// exactly as that type does.
    ///
    /// The mark is [`ParamText::Keys`], and the checker reads it there: a key
    /// is read back as plain text by `Core\Arr::keys`, a `foreach` and a dump,
    /// so a value carrying `secret` may not reach it
    /// (`rule:security/taint-propagation`). It sits at the position itself: on
    /// an array's element, on a callable's result, or on a whole option.
    /// [`KeyOrigin`] says which values those are. **What it spends:** compile
    /// time only.
    Keys(KeyOrigin, &'static CoreTy),
}

/// Which values a [`CoreTy::Keys`] position turns into keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyOrigin {
    /// The values at this position: an array's elements, or what a callable
    /// returns.
    Values,
    /// This option names a cell of each row of the member's first argument,
    /// and those cells become keys, as `Core\Arr::column`'s `indexBy` does.
    /// The keys come from the rows only when the option is given.
    Cells,
}

/// A `Core` type alias — `rule:types/type-alias`'s class-scoped member,
/// declared in Rust because its owner is.
///
/// A roster of its own, beside [`ENUMS`], for the reason that one is: the
/// owner is named in the alias's own name, so no [`CoreClass`] row changes
/// when an alias is added. [`aliases_of`] lists one class's.
#[derive(Clone, Copy, Debug)]
pub struct CoreAlias {
    /// The fully-qualified name, `Core\Bytes::Source`. The part before `::` is
    /// the owner class, and it must be a registered class.
    pub name: &'static str,
    /// What a program's own `Core\Bytes::Source` is: the type its parameter,
    /// property or return type takes when it writes the alias.
    pub ty: CoreTy,
    /// Its card: what the alias is for, in one or two sentences.
    pub doc: ClassDoc,
}

impl CoreAlias {
    /// The class whose body declares this alias, `Core\Bytes` for
    /// `Core\Bytes::Source`.
    #[must_use]
    pub fn owner(&self) -> &'static str {
        self.name
            .split_once("::")
            .map_or(self.name, |(owner, _)| owner)
    }

    /// The alias's own name, after its owner's `::`.
    #[must_use]
    pub fn short_name(&self) -> &'static str {
        self.name
            .rsplit_once("::")
            .map_or(self.name, |(_, short)| short)
    }
}

/// `Core\Bytes::Source`'s own type: what a program's parameter written
/// `Core\Bytes::Source` takes.
const BYTE_SOURCE: &[CoreTy] = &[
    CoreTy::TaintedBytes,
    CoreTy::Instance(r"Core\IO\File"),
    CoreTy::Instance(r"Core\Request\Part"),
    CoreTy::Instance(r"Core\Request\BodyStream"),
];

/// Every `Core` type alias, `rule:core-api/a-member-takes-the-source-the-program-holds`'s
/// two first.
///
/// `Source` is every source that can give its start without being consumed
/// and can be read in any order. `Chunks` is every walk of byte chunks, which
/// a member can read once, forward. A member that reads forward takes both,
/// written `Core\Bytes::Source|Core\Bytes::Chunks`.
pub const ALIASES: &[CoreAlias] = &[
    CoreAlias {
        name: r"Core\Bytes::Source",
        ty: CoreTy::Union(BYTE_SOURCE),
        doc: ClassDoc {
            short: "Bytes a member can read from the start or in any order: `bytes`, an open \
                    file, an uploaded file or the request body.",
        },
    },
    CoreAlias {
        name: r"Core\Bytes::Chunks",
        ty: CoreTy::Iterated(&CoreTy::TaintedBytes),
        doc: ClassDoc {
            short: "Bytes that arrive in pieces: an array, a generator or any other loop over \
                    `bytes` values, read once from the first piece to the last.",
        },
    },
];

/// Looks a `Core` type alias up by its full name, `Core\Bytes::Source`.
#[must_use]
pub fn core_alias(name: &str) -> Option<&'static CoreAlias> {
    ALIASES.iter().find(|found| found.name == name)
}

/// Every alias `class` declares, in [`ALIASES`]'s order.
pub fn aliases_of(class: &str) -> impl Iterator<Item = &'static CoreAlias> + '_ {
    ALIASES.iter().filter(move |alias| alias.owner() == class)
}

/// The one name a trailing [`CoreTy::Options`] bag is callable by, for every
/// member that has one — `rule:core-api/shape-rules`
/// R2's "the trailing bag by the one name `options`".
///
/// It lives beside the type rather than on the row because it is a property of
/// *being* a bag: a per-row spelling would be 60 copies of one string and a
/// question at every call site about which one this member chose. That is also
/// why [`CoreMethod::names`] carries no entry for it — there is nothing
/// per-row to record.
pub const OPTIONS_NAME: &str = "options";

/// The type variable [`CoreTy::Key`] interns as. No program can write it, since
/// a type variable in source is a name and this is not one.
pub const KEY_VAR: &str = "#key";

/// The type variable the key of a member on [`crate::arr::KEEPS_KEYS`]
/// interns as, in its subject and its result. A call binds it to the enum `E`
/// of an `array<E, T>` subject, and leaves it unbound for an array keyed by
/// strings, whose result is then a plain `array<T>`.
pub const ARRAY_KEY_VAR: &str = "#arraykey";

/// The type variable a value that becomes a key of the result interns as, in
/// a member on [`crate::arr::CASE_KEYS`]: `groupBy`'s bucket and `flip`'s
/// values. A call binds it to the enum `E` when that value is exactly `E`, and
/// the result is then keyed by `E`. Bound to anything else, it is the type the
/// row writes, and the result is keyed by strings.
pub const CASE_KEY_VAR: &str = "#casekey";

/// The key an array parameter of `Core` interns with where its element type
/// cannot show that the keys are outside text, such as `array<int>`. It takes
/// the keys of any array, so an `array<tainted string, int>` fits, and only at
/// the array the row writes: an array a type variable binds to keeps its own
/// key. It prints as `array<T>`, and no call binds it.
pub const ANY_KEY_VAR: &str = "#anykey";

/// The key the result of a member on [`crate::arr::COPIES_KEYS`] interns with.
/// A call binds it to `tainted string` when an argument's keys can come from
/// outside the program, and the result is then `array<tainted string, T>`.
/// Otherwise the result is the plain `array<T>` the row writes.
pub const COPIED_KEY_VAR: &str = "#copiedkey";

/// One option inside a [`CoreTy::Options`] bag: its name, its type, and the
/// value a call that leaves it out passes.
///
/// The default is stated here rather than in [`CoreMethod::defaults`] because
/// an option is named, not positional — there is no end-alignment rule that
/// could relate a run of defaults to a set of names, and stating it beside the
/// name is the only arrangement in which the two cannot drift apart.
#[derive(Clone, Copy, Debug)]
pub struct CoreOption {
    /// The option's own name, `camelCase` per `rule:core-api/identifier-casing` — what a call site
    /// writes on the left of the `:` in `{ step: 2 }`.
    pub name: &'static str,
    /// Its declared type. Never itself a [`CoreTy::Options`]: a bag flattens
    /// to one ABI argument per option, and a nested one would have nothing to
    /// flatten into.
    pub ty: CoreTy,
    /// The constant a call that omits this option passes — materialized at the
    /// call site by `nvs_ir::lower::lower_call_args`, exactly as an omitted
    /// positional parameter's default is.
    pub default: Const,
}

/// One field of one arm of a [`CoreTy::Shape`]: its name, its type, and
/// whether a call site may leave it out — `rule:core-api/shape-parameter`.
///
/// Modelled on [`CoreOption`] and differing in exactly one field. A bag's
/// option is optional *by construction*, so its default is a bare [`Const`];
/// a shape's field states its own required-ness, so its default is an
/// [`Option<Const>`] where `None` means required. That single difference is
/// why the two are not one type: folding them would put a "required?" question
/// on every option, where the answer is already known.
///
/// A qualifier classification lands **here** rather than on the parameter —
/// `Db\Settings`'s `host` is a [`CoreTy::Text`] at [`Qual::Sink`] because
/// `rule:core-classes/db-capabilities` makes an address a
/// sink, while the shape as a whole classifies nothing.
#[derive(Clone, Copy, Debug)]
pub struct CoreField {
    /// The field's own name, `camelCase` per `rule:core-api/identifier-casing` — what a call site
    /// writes on the left of the `:` in `{ driver: Driver::Sqlite }`.
    pub name: &'static str,
    /// Its declared type. Never itself a [`CoreTy::Shape`] —
    /// `a_shape_is_only_ever_a_whole_parameter` holds that — and nullable
    /// exactly where [`Self::default`] is [`Const::NeverWritten`], which
    /// `a_nullable_shape_field_omits_as_the_never_written_marker` holds. A
    /// field that admits `null` and omitted as one would reach the helper as
    /// the same argument whether it was written or not; the marker is what
    /// keeps the two apart
    /// (`rule:core-api/a-nullable-field-omits-as-the-never-written-marker`).
    pub ty: CoreTy,
    /// `None` — **required**. `Some(c)` — omittable, and `c` is the constant
    /// an omitting call site passes, materialized by
    /// `nvs_ir::lower::lower_call_args` exactly as a [`CoreOption::default`]
    /// is.
    pub default: Option<Const>,
}

/// One optional parameter's default value.
///
/// The registry's counterpart of `nvs_types::defaults::ConstArg`, kept
/// separate for the reason [`CoreTy`] is kept separate from
/// `nvs_types::ty::Ty`: this states what the *signature* writes, and `nvs-types`
/// translates it into the one representation the checker and `nvs-ir` share.
/// Only the shapes that enum can already emit are expressible — a member whose
/// signature defaults to a value it cannot state cannot be registered until
/// `nvs_types::defaults` grows that variant, which is exactly the friction
/// this crate wants around a signature the whole language resolves against.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Const {
    /// `null` — an option that was **not given**.
    ///
    /// `rule:core-api/shape-rules` R2 makes every option optional, but the registry writes several
    /// whose type has no "absent" value in it: `Core\Arr::sort`'s
    /// `{ by?: callable, comparator?: callable }` are the first two — a
    /// `callable` cannot be a "no callback" callable, and inventing a
    /// do-nothing one would silently change the answer. So the *declared*
    /// type stays what a call site may write, and the default an omitting
    /// call site passes is this: the helper reads `Tag::Null` and takes its
    /// own not-given path.
    ///
    /// This is the only default whose value is not of its option's declared
    /// type, and deliberately: writing the type as `?callable` instead would
    /// make it admit `null`, and an option that admits `null` states its
    /// omission with [`Self::NeverWritten`] — which is the pairing
    /// `a_nullable_option_omits_as_the_never_written_marker` holds, and
    /// the reason the declared type stays what a call site may write.
    Null,
    /// **Not a value**: the never-written marker, which is what an omitting
    /// call site materializes for a **nullable** option or shape field —
    /// `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`.
    ///
    /// The one default a call site cannot also write, and that is the whole of
    /// what it buys: a field admitting `null` reaches the helper under
    /// `nvs_runtime::Tag::Null` when a program wrote one and under
    /// `Tag::Unset` when it wrote nothing, so a member with a removal to offer
    /// can tell *leave this alone* from *clear this*
    /// (`rule:core-api/omission-is-not-a-written-null`). An in-band sentinel —
    /// `""`, a reserved string — is a value the field's own type admits, so
    /// user data can arrive as one by accident; this is a tag the type system
    /// has no spelling for at all.
    ///
    /// It costs nothing: `Tag::Unset` is one more discriminant on a
    /// representation that already carries one, it is not refcounted, and the
    /// omitting call site emits one constant either way
    /// (`rule:core-api/the-bag-abi-is-unchanged`).
    ///
    /// **Paired with the declared type, and the pairing is checked.** This is
    /// admitted exactly where the field admits `null`, and refused everywhere
    /// else — `a_nullable_option_omits_as_the_never_written_marker` and
    /// `a_nullable_shape_field_omits_as_the_never_written_marker` hold both
    /// halves. A non-nullable field keeps [`Self::Null`] and lowers exactly as
    /// it does today.
    NeverWritten,
    /// A `bool` default.
    Bool(bool),
    /// An `int` default.
    Int(i64),
    /// A `uint` default.
    Uint(u64),
    /// A `float` default.
    Float(f64),
    /// A `string` default, already cooked — a registry row writes the bytes it
    /// means, so there is no escape grammar here at all.
    Str(&'static str),
    /// A `bytes` default, as the octets themselves.
    ///
    /// Separate from [`Self::Str`] rather than reusing it, because the two
    /// differ in exactly the way `rule:types/bytes` says they do: a `bytes` default carries no UTF-8 promise, so it is
    /// written as a byte string (`b"…"`) and materialized under `Tag::Bytes`.
    /// Passing a `Str` default into a `bytes` parameter would be a type lie
    /// the helper would have to `FATAL` on — `Core\Bytes::join`'s
    /// `$separator = ""` is the row that wanted this variant, and the module
    /// doc there records what it was blocked on.
    Bytes(&'static [u8]),
    /// The **empty array**, `[]` — the only array a default is ever written
    /// as.
    ///
    /// A variant of its own rather than a general array constant, because no
    /// signature writes a populated one: `Core\Arr::replaceRange`'s
    /// `$replacement = []` is the row that wanted this, and "nothing to
    /// splice in" is the only array default a member has a use for. A
    /// populated one would also have to state its keys, which is a second
    /// literal grammar this table has no reason to grow.
    ///
    /// It costs one allocation per *use site*, exactly as [`Self::Str`] does
    /// and for the same reason — an array is refcounted, so a call that omits
    /// the argument materializes a fresh empty one rather than sharing a
    /// static. That is a byte per call the caller was going to spend anyway
    /// on the `[]` it would otherwise have written.
    EmptyArray,
    /// A [`CoreTy::Enum`] case, by enum name and case name — the default for
    /// an option whose type is a `Core` enum.
    ///
    /// Named rather than written as the integer it is so that the default and
    /// the case cannot drift apart: `rule:enums/no-class-machinery` makes a case an integer
    /// constant, and [`ENUMS`] is the one place that constant is stated.
    /// `nvs_types::core_lib` resolves it there; `every_enum_case_default_names_a_real_case`
    /// holds that it resolves at all.
    EnumCase(&'static str, &'static str),
    /// A `Core`-owned **instance**, named by the symbol that builds it and the
    /// constant arguments it takes — `Core\Time\Zone::UTC` is
    /// `Zone::of("UTC")`.
    ///
    /// The one variant with no scalar under it, and the only shape a
    /// [`CoreTy::Instance`]-typed [`CoreConst`] can have: an instance has a
    /// heap layout that nothing outside [`crate::instance`] lays out, so what
    /// is stated here is the *call* that produces one rather than the bytes it
    /// holds. `nvs-ir` lowers it to exactly the `InstKind::CoreCall` a written
    /// `Zone::of("UTC")` lowers to — so a constant is still `rule:enums/no-class-machinery`'s
    /// "inlined at every use site" and still has no storage, no descriptor and
    /// no address; what it has instead is one allocation per use site, which
    /// is what an instance costs however it is reached.
    ///
    /// **A constant's value only, never an option or a parameter default.**
    /// A default is materialized inside an argument list whose ownership rule
    /// is "borrowed", and a fresh instance there would have no owner to
    /// release it; `a_built_constant_is_never_a_default` holds that.
    Built {
        /// The `Core` symbol that builds the value — a member of the class the
        /// constant is declared on, so the two cannot drift apart.
        symbol: &'static str,
        /// Its arguments, positional, each a constant in its own right.
        args: &'static [Const],
    },
}

/// One member's reference documentation — the card, not the essay.
///
/// `rule:core-api/reference-card`'s five fields, as plain static data next to the row they describe,
/// so the one artifact that provably matches the shipped behaviour is also
/// the one that documents it. Every field is inline markdown, one or two
/// sentences; long-form prose stays in the website's pages, and that rule's
/// *Declined* list says why. **An empty string or an empty slice means
/// "not written yet"**, never "there is nothing to say": `nvs meta --json`
/// omits such a field, and a consumer shows it as missing
/// (`rule:core-api/field-wise-precedence`).
///
/// Spends memory per process, never per request — static strings in
/// `.rodata`, a few hundred bytes per documented member, as that rule's
/// *Memory* line prices it.
#[derive(Clone, Copy, Debug)]
pub struct MethodDoc {
    /// What the member does, in one or two sentences.
    pub short: &'static str,
    /// One entry per positional parameter, in [`CoreMethod::params`]'s
    /// order, and then **one per option** of a trailing bag under the
    /// option's own name — a consumer looks a description up by the name the
    /// published signature gives the row, and a bag has no name of its own.
    /// [`ParamDoc::shape`] is for a shape-typed parameter with fixed keys,
    /// which an options bag is not ([`CoreTy::Options`] owns why).
    pub params: &'static [ParamDoc],
    /// What the member answers with, beyond the type the row already states.
    pub ret: &'static str,
    /// Every error the member throws, and when.
    pub errors: &'static [ErrorDoc],
}

/// A shape's fields, already joined, between braces the way `nvs fmt` writes a
/// shape: `{ name: string, age?: int }`, and `{}` for one with none. Every
/// place that prints a shape type goes through it, so a signature, a
/// diagnostic and a hover spell a shape as the code beside them does.
#[must_use]
pub fn braced(fields: &str) -> String {
    if fields.is_empty() {
        "{}".to_owned()
    } else {
        format!("{{ {fields} }}")
    }
}

/// One parameter's name and description.
///
/// A **key**, not the name's home: [`CoreMethod::names`] is where a
/// parameter's name lives, and this must equal it entry for entry —
/// `a_documented_rows_param_docs_agree_with_its_names` holds the two
/// together. The card hangs a description off a name the row already
/// declares, so a documented member cannot end up with two spellings of one
/// parameter and no rule about which a caller writes.
#[derive(Clone, Copy, Debug)]
pub struct ParamDoc {
    /// The name as the signature writes it, without the `$` — `s`, `pattern`,
    /// `options`.
    pub name: &'static str,
    /// What the parameter is, in one sentence.
    pub desc: &'static str,
    /// For a shape-typed parameter — an options bag — one entry per key;
    /// empty for a parameter that is not a shape.
    pub shape: &'static [ShapeKeyDoc],
}

/// One key of a shape-typed parameter.
#[derive(Clone, Copy, Debug)]
pub struct ShapeKeyDoc {
    /// The key's own name — what a call site writes on the left of the
    /// `:` in `{ pretty: true }`.
    pub key: &'static str,
    /// Its type, spelled as the published signature spells it — `bool`, `int`, `?string`.
    pub ty: &'static str,
    /// What the key does, in one sentence.
    pub desc: &'static str,
}

/// One error a member throws.
#[derive(Clone, Copy, Debug)]
pub struct ErrorDoc {
    /// The thrown class's name as a `catch` writes it — the `Core\Error`
    /// tree's, so `RuntimeError`, `ParseError`, and not a namespaced
    /// spelling the language has no such class under.
    pub error: &'static str,
    /// When it is thrown, in one sentence.
    pub desc: &'static str,
}

/// Where the text a `Core` member returns comes from: [`CoreMethod::text`].
///
/// It reaches a plain `string` or `bytes` in the return, at any depth, and a
/// `secret` one too, whose taint axis is plain. A return the row already
/// writes as `tainted` needs no mark. `nvs_types::core_lib` reads it once, when
/// it seeds the row's signature, so the mark costs nothing at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOrigin {
    /// No mark. A row that returns text answers it `tainted`, as
    /// [`Self::Source`] does, and `taint_signatures.rs` fails on it.
    Unmarked,
    /// The text is made only from the arguments and the program's own state.
    /// It is `tainted` when a [`Qual::Contagious`] argument is.
    Derived,
    /// The text comes from outside the program: a request, a reply, a stored
    /// object, a decoded document. It is always `tainted`.
    Source,
    /// The text never comes from outside, and the sentence says why. It is
    /// `tainted` only when a [`Qual::Contagious`] argument is, as
    /// [`Self::Derived`] is.
    Clean(&'static str),
}

impl TextOrigin {
    /// This mark on a row that returns `ty`, and [`Self::Unmarked`] where `ty`
    /// has no plain text. A shared row builder writes it once for every row it
    /// makes, so a reader that returns an `int` carries no mark.
    #[must_use]
    pub const fn on(self, ty: &CoreTy) -> Self {
        if ty.has_plain_text() {
            self
        } else {
            Self::Unmarked
        }
    }

    /// Whether the checker answers this row's text `tainted` whatever its
    /// arguments are.
    #[must_use]
    pub const fn always_tainted(self) -> bool {
        matches!(self, Self::Unmarked | Self::Source)
    }
}

impl CoreTy {
    /// Whether this return type has text that is plain on the `tainted` axis
    /// anywhere a caller can read it: a `string` or `bytes`, `secret` or not,
    /// at any depth. Such a return needs a [`TextOrigin`] other than
    /// [`TextOrigin::Unmarked`], and a `tainted` one needs none.
    #[must_use]
    pub const fn has_plain_text(&self) -> bool {
        match self {
            Self::Str | Self::Bytes | Self::SecretStr | Self::SecretBytes => true,
            Self::Array(inner)
            | Self::Iterated(inner)
            | Self::Nullable(inner)
            | Self::Dispatched(inner)
            | Self::Alias(_, inner) => inner.has_plain_text(),
            Self::Union(members) | Self::InstanceAt(_, members) => {
                let mut at = 0;
                while at < members.len() {
                    if members[at].has_plain_text() {
                        return true;
                    }
                    at += 1;
                }
                false
            }
            Self::Shape(arms) => {
                let mut arm = 0;
                while arm < arms.len() {
                    let mut field = 0;
                    while field < arms[arm].len() {
                        if arms[arm][field].ty.has_plain_text() {
                            return true;
                        }
                        field += 1;
                    }
                    arm += 1;
                }
                false
            }
            _ => false,
        }
    }
}

/// One `Core` member.
#[derive(Clone, Copy, Debug)]
pub struct CoreMethod {
    /// The member's own name, `camelCase` per `rule:core-api/identifier-casing`.
    pub name: &'static str,
    /// The `$name` each positional parameter is callable by — one per entry of
    /// [`Self::positional`], in the same order, and **the spelling the
    /// published signature writes**.
    ///
    /// `rule:core-api/shape-rules` R2 is the
    /// rule: every `Core` parameter is callable by name under exactly the
    /// rules a user-declared method has, so a name is compatibility surface
    /// and renaming one is a breaking change. This list is the one source of
    /// those names, and `nvs meta --json` publishes it.
    ///
    /// A trailing options bag has no entry here: its one name is
    /// [`OPTIONS_NAME`], which is why this is aligned to [`Self::positional`]
    /// rather than to [`Self::params`]. A variadic tail keeps its entry, so
    /// the alignment holds for every row, but R2 also says a name never
    /// reaches one — the entry documents the tail, it does not open it.
    pub names: &'static [&'static str],
    /// Each parameter's declared type, positional. `rule:core-api/shape-rules` R1 puts the
    /// subject first, and R2 puts an options bag ([`CoreTy::Options`]) last if
    /// the member has one.
    pub params: &'static [CoreTy],
    /// Defaults for the *trailing* optional positional parameters, aligned to
    /// the end of [`Self::positional`] — so `positional().len() -
    /// defaults.len()` is how many arguments a call must supply, and an empty
    /// slice means every positional parameter is required.
    ///
    /// A trailing options bag is excluded on both sides of that subtraction:
    /// it is optional by construction and carries its own per-option defaults,
    /// so it never appears here. See [`CoreTy::Options`].
    ///
    /// Aligned to the end rather than carrying one entry per parameter because
    /// that is the only arrangement the language allows: a required parameter
    /// can never follow an optional one (`E_PARAM_DEFAULT_ORDER`), so a
    /// per-parameter list would be a run of `None` followed by a run of `Some`
    /// and every row would spell out the `None`s.
    pub defaults: &'static [Const],
    /// The declared return type.
    pub return_ty: CoreTy,
    /// Where the text this member returns comes from — the mark
    /// `rule:security/tainted-sources` reads on the return side.
    /// [`TextOrigin::Unmarked`] on a row that returns text makes the text
    /// `tainted`, so a member added later is safe until its author says
    /// otherwise. A row that returns no text keeps `Unmarked`.
    pub text: TextOrigin,
    /// The linker symbol its implementation is reachable at — what
    /// [`crate::symbols`] hands the JIT and what `nvs-ir` records in the
    /// instruction it lowers a call to. Prefixed `nvs_core_` so a `Core`
    /// member is never mistakable for a `nvs_runtime` primitive in a
    /// disassembly.
    pub symbol: &'static str,
    /// The member's reference documentation, or `None` for a row not yet
    /// documented —
    /// `rule:core-api/reference-card`'s
    /// seam. Read by `nvs meta --json` and by nothing on the request path;
    /// the runtime dispatches on [`Self::symbol`] and never looks here.
    pub doc: Option<&'static MethodDoc>,
}

impl CoreTy {
    /// This type's `rule:security/unclassified-parameter-refuses-tainted` classification, or `None` for a type that
    /// carries none — every type that is not a `string`/`bytes` *parameter*,
    /// and the unclassified [`Self::Str`]/[`Self::Bytes`] spellings, whose
    /// `None` is the refusal rather than an omission.
    ///
    /// A [`Self::Union`] answers the mark its arms declare — that variant's own
    /// docs hold the rule and what a disagreement answers. A [`Self::Array`]
    /// answers its element's mark when that mark is [`Qual::Contagious`],
    /// [`Qual::Launder`] or [`Qual::Neutral`], and `None` for every other
    /// element, `Sink` included. A contagious element carries the bit back out
    /// to the result, a laundered one is escaped into it, and a neutral one
    /// puts no byte of itself into the result, so those are the three whose
    /// admission is sound, exactly as they are for a scalar parameter. An
    /// element read through a union takes the union's mark, so
    /// `Core\Mail::send`'s `array<string|Core\Mail\Address>` admits a tainted
    /// address because its text arm is neutral. An `array<…>` whose entries
    /// must stay untainted writes its element [`Qual::Sink`], as
    /// `Core\Process::run`'s argument list does.
    #[must_use]
    pub const fn classification(&self) -> Option<Qual> {
        match self {
            Self::Text(qual)
            | Self::Path(qual)
            | Self::Program(qual)
            | Self::ClassName(qual)
            | Self::Blob(qual)
            | Self::SecretBlob(qual)
            | Self::SecretText(qual)
            | Self::StringHoles(_, qual) => Some(*qual),
            // The one spelling whose classification is fixed by the variant
            // rather than written beside it: an entry's content becomes the
            // instruction "execute this file", so `rule:security/sink-predicate` makes every one
            // of them a sink and there is no cell for a row to say otherwise
            // in. See [`Self::Entry`].
            Self::Entry => Some(Qual::Sink),
            Self::Union(members) => Self::union_classification(members, None),
            // `?T` is `null|T`, and `null` has no cell, so the mark is the inner type's — as a
            // union's is its text arm's.
            Self::Nullable(inner) => inner.classification(),
            // An alias names the member's own type, whose arms carry the marks.
            Self::Alias(_, inner) => inner.classification(),
            // A key mark is not a classification: the wrapped type's is.
            Self::Keys(_, inner) => inner.classification(),
            // `Core\Str::join`'s parts: every entry's bytes are in the answer,
            // so a tainted entry is admitted exactly where the answer can
            // carry the bit, as a contagious `string` parameter is.
            // `Core\Html::attributes`'s map: every entry is escaped on the way
            // into the answer, so a tainted entry is admitted, as a launderer's
            // `string` parameter admits one. `Core\Mail::send`'s recipients:
            // the answer has no byte of any entry, so a tainted entry is
            // admitted, as a neutral `string` parameter admits one.
            Self::Array(elem) => match elem.classification() {
                Some(Qual::Contagious) => Some(Qual::Contagious),
                Some(Qual::Launder) => Some(Qual::Launder),
                Some(Qual::Neutral) => Some(Qual::Neutral),
                _ => None,
            },
            // `Core\IO::writeStream`'s chunks: a walk whose element is written
            // `Neutral` puts no byte of it into the answer, so it admits a
            // walk of tainted elements, such as `Core\Request::bodyStream()`.
            // Every other element mark answers `None`, as an array's does.
            Self::Iterated(elem) => match elem.classification() {
                Some(Qual::Neutral) => Some(Qual::Neutral),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether this is one of the `string`/`bytes` spellings that has no cell
    /// to write a classification in.
    ///
    /// The distinction the union walk needs and the parameter gate makes:
    /// these four *could* carry a mark and do not, which
    /// `rule:security/unclassified-parameter-refuses-tainted` turns into a
    /// refusal, where an `int` or a class instance was never a qualifier
    /// question at all. The leaf list is here because both readers ask.
    const fn is_unclassified_string(&self) -> bool {
        matches!(
            self,
            Self::Str | Self::Bytes | Self::SecretStr | Self::SecretBytes
        )
    }

    /// The mark a union's arms declare, carrying the one found so far.
    ///
    /// An arm with no cell — an `int`, a class instance, an enum case —
    /// contributes nothing, so `Pattern|string` answers what its text arm
    /// says. An arm that could carry a mark and does not makes the whole union
    /// unclassified, and so do two arms that disagree: both answer `None`,
    /// which refuses a qualified argument exactly as [`Qual::Sink`] does, and
    /// a union that means anything else says so on every arm that can hold it.
    const fn union_classification(members: &[Self], found: Option<Qual>) -> Option<Qual> {
        match members {
            [] => found,
            [head, rest @ ..] => {
                if head.is_unclassified_string() {
                    return None;
                }
                match (head.classification(), found) {
                    (None, carried) => Self::union_classification(rest, carried),
                    (Some(mark), None) => Self::union_classification(rest, Some(mark)),
                    (Some(mark), Some(carried)) if mark.same_as(carried) => {
                        Self::union_classification(rest, Some(carried))
                    }
                    _ => None,
                }
            }
        }
    }

    /// This type in the spelling a program writes it — the published signature's, so
    /// `Text(Sink)` is `string` and `Iterated(T)` is the shapes `foreach`
    /// accepts.
    ///
    /// Here rather than in a consumer because more than one of them asks:
    /// `nvs meta --json` prints it as a row's `type`, and `nvs_lsp::completion`
    /// puts it in the detail column of a member offered off a `Core` receiver.
    /// A type has one spelling, and a second copy of this match is how the
    /// documentation and the editor start disagreeing about what a member
    /// takes. A consumer holding an interned type spells it with
    /// `nvs_types::TypeInterner::describe` instead — that is the checker's own
    /// answer for a type it has already resolved, and this is the registry's
    /// for a row nothing has resolved yet.
    ///
    /// The wildcard arm is the one `#[non_exhaustive]` requires, and it is
    /// where a variant this has not learned to spell would show up.
    #[must_use]
    pub fn spelled(&self) -> String {
        match self {
            Self::Bool => "bool".into(),
            Self::Int => "int".into(),
            Self::Uint => "uint".into(),
            Self::Float => "float".into(),
            Self::Decimal => "decimal".into(),
            // `rule:security/isolate-shares-nothing`'s entry is a `string` in the published signature: the method form
            // it also accepts is a *written shape* rather than a second type, so
            // spelling it as a union here would document a `callable` variable as
            // accepted where `nvs_types::expr::isolate` refuses one.
            Self::Str
            | Self::Text(_)
            | Self::Path(_)
            | Self::Program(_)
            | Self::ClassName(_)
            | Self::Key
            | Self::Entry => "string".into(),
            Self::StringHoles(key, _) => format!("string<{}>", key.spelled()),
            Self::PropertyPath(root) => format!("propertyPath<{}>", root.spelled()),
            Self::Bytes | Self::Blob(_) => "bytes".into(),
            Self::SecretBytes | Self::SecretBlob(_) => "secret bytes".into(),
            Self::SecretStr | Self::SecretText(_) => "secret string".into(),
            Self::TaintedStr => "tainted string".into(),
            Self::TaintedBytes => "tainted bytes".into(),
            Self::SecretTaintedStr => "secret tainted string".into(),
            Self::SecretTaintedBytes => "secret tainted bytes".into(),
            Self::Void => "void".into(),
            Self::Mixed => "mixed".into(),
            Self::Object => "object".into(),
            Self::Array(elem) => format!("array<{}>", elem.spelled()),
            Self::Callable => "callable".into(),
            // Not `string`, which is what it lowers to: the position takes
            // `Mailer::send` and refuses every `string` a program could write,
            // so spelling it as one would document an accepted argument that is
            // refused. See [`Self::MethodRef`].
            Self::MethodRef => "method".into(),
            Self::ShapeOfCallables(_) => "{ name: callable(): T, ... }".into(),
            // Spelled as the grammar writes it, because a program can write this
            // one: the parameters in their own order and the mandatory return
            // type after the colon.
            Self::CallableSig(params, ret) => {
                let params: Vec<String> = params.iter().map(Self::spelled).collect();
                format!("callable({}): {}", params.join(", "), ret.spelled())
            }
            Self::Var(name)
            | Self::Bounded(name, _)
            | Self::Written(name)
            | Self::WrittenReturning(name, _) => (*name).into(),
            Self::Union(members) => members
                .iter()
                .map(Self::spelled)
                .collect::<Vec<_>>()
                .join("|"),
            Self::SingleValueInt(value) => value.to_string(),
            Self::Nullable(inner) => format!("?{}", inner.spelled()),
            // The mark is not a type: the wrapped type is what a program writes.
            Self::Dispatched(inner) | Self::Keys(_, inner) => inner.spelled(),
            // The name the program writes. The type it stands for is on the
            // owner class's card.
            Self::Alias(name, _) => (*name).into(),
            Self::Enum(name) | Self::Instance(name) => (*name).into(),
            Self::InstanceAt(name, args) => {
                let args: Vec<String> = args.iter().map(Self::spelled).collect();
                format!("{name}<{}>", args.join(", "))
            }
            Self::EnumCase(owner, case) => format!("{owner}::{case}"),
            Self::Iterated(elem) => {
                let elem = elem.spelled();
                format!("array<{elem}>|Iterable<{elem}>|Iterator<{elem}>")
            }
            Self::Variadic(elem) => format!("{} ...", elem.spelled()),
            Self::Options(options) => {
                let fields: Vec<String> = options
                    .iter()
                    .map(|option| format!("{}?: {}", option.name, option.ty.spelled()))
                    .collect();
                braced(&fields.join(", "))
            }
            // Each arm as the grammar writes a shape, arms joined as a union:
            // a field with a default is one a call site may leave out.
            Self::Shape(arms) => {
                let arms: Vec<String> = arms
                    .iter()
                    .map(|arm| {
                        let fields: Vec<String> = arm
                            .iter()
                            .map(|field| {
                                let optional = if field.default.is_some() { "?" } else { "" };
                                format!("{}{optional}: {}", field.name, field.ty.spelled())
                            })
                            .collect();
                        braced(&fields.join(", "))
                    })
                    .collect();
                arms.join("|")
            }
        }
    }

    /// Whether this type is a `string` or `bytes`, classified or not — the one
    /// place a consumer asks the question without caring which spelling it is
    /// looking at.
    #[must_use]
    pub const fn is_text_like(&self) -> bool {
        matches!(
            self,
            Self::Str
                | Self::Bytes
                | Self::Text(_)
                | Self::Path(_)
                | Self::Program(_)
                | Self::ClassName(_)
                | Self::Blob(_)
                | Self::SecretBytes
                | Self::SecretBlob(_)
                | Self::SecretStr
                | Self::SecretText(_)
        )
    }

    /// What this parameter's text names — [`ParamText::Path`] for
    /// [`Self::Path`] and for [`Self::Entry`], whose string form is the path of
    /// the script an isolate runs, [`ParamText::ClassName`] for
    /// [`Self::ClassName`], and [`ParamText::Plain`] for every other type.
    /// `?T` answers what `T` does.
    ///
    /// The one place the question is answered, so the checker and an editor
    /// read the same mark: [`CoreMethod::param_text`] asks it of one
    /// parameter, and `nvs_types` asks it of each field of a shape.
    #[must_use]
    pub const fn param_text(&self) -> ParamText {
        match self {
            Self::Path(_) | Self::Entry => ParamText::Path,
            Self::Program(_) => ParamText::Program,
            Self::ClassName(_) => ParamText::ClassName,
            Self::Dispatched(_) => ParamText::Dispatched,
            Self::Keys(origin, _) => ParamText::Keys(*origin),
            Self::Nullable(inner) | Self::Alias(_, inner) => inner.param_text(),
            // A key mark on an array's element or on a callable's result is
            // the parameter's: the checker finds the element or the result in
            // the argument's own type. No other mark is read through either.
            Self::Array(inner) | Self::CallableSig(_, inner) => match inner.param_text() {
                ParamText::Keys(origin) => ParamText::Keys(origin),
                _ => ParamText::Plain,
            },
            _ => ParamText::Plain,
        }
    }
}

/// What a `string` parameter's text names, beyond being text.
///
/// Read by two consumers. The type checker resolves a relative string literal
/// written at a [`Self::Path`] parameter against the directory of the file
/// that wrote it (`rule:programs/relative-paths-resolve-from-their-file`). An
/// editor offers file names at a [`Self::Path`] parameter and class names at a
/// [`Self::ClassName`] one. A `Core` row states it with [`CoreTy::Path`] or
/// [`CoreTy::ClassName`]; a user method states [`Self::Path`] with the
/// `#[Core\Path]` attribute on the parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ParamText {
    /// Ordinary text, and every parameter that is not a `string` at all.
    #[default]
    Plain,
    /// A file path.
    Path,
    /// A program: a file path, or a bare name the runtime looks up on `PATH`.
    Program,
    /// A fully-qualified class name.
    ClassName,
    /// Not text: a value the member hands to a method or a property it picks
    /// by name when the program runs. [`CoreTy::Dispatched`] owns the rule.
    Dispatched,
    /// Not text: values the member turns into keys of the array it returns.
    /// For an array argument they are its elements, and for a callable they
    /// are what it returns. [`CoreTy::Keys`] owns the rule.
    Keys(KeyOrigin),
}

impl CoreMethod {
    /// This member's trailing options bag, or `None` for a member with none —
    /// the one place the "always last" rule of [`CoreTy::Options`] is read,
    /// so no consumer scans [`Self::params`] for it a second time.
    #[must_use]
    pub fn options(&self) -> Option<&'static [CoreOption]> {
        match self.params.last() {
            Some(CoreTy::Options(options)) => Some(options),
            _ => None,
        }
    }

    /// The type each argument past this member's fixed parameters is checked
    /// against, or `None` for a member with no variadic tail — the one place
    /// the "always last" rule of [`CoreTy::Variadic`] is read.
    #[must_use]
    pub fn variadic(&self) -> Option<&'static CoreTy> {
        match self.params.last() {
            Some(CoreTy::Variadic(elem)) => Some(elem),
            _ => None,
        }
    }

    /// This member's **written** type parameters, in the order a call site's
    /// `<...>` list binds them — [`CoreTy::Written`]'s first-appearance order
    /// over [`Self::params`] and then [`Self::return_ty`], with a name that
    /// appears twice counted once.
    ///
    /// Empty for all but a handful of members, and the cheap test a call site
    /// runs before doing any of this work at all.
    #[must_use]
    pub fn written(&self) -> Vec<&'static str> {
        let mut found = Vec::new();
        for param in self.params {
            collect_written(param, &mut found);
        }
        collect_written(&self.return_ty, &mut found);
        found
    }

    /// Each [`CoreTy::Bounded`] parameter's variable and its bound, in
    /// parameter order. Only a whole parameter is read: the variant is not
    /// written nested inside another type.
    #[must_use]
    pub fn bounded(&self) -> Vec<(&'static str, &'static CoreTy)> {
        self.params
            .iter()
            .filter_map(|param| match param {
                CoreTy::Bounded(name, bound) => Some((*name, *bound)),
                _ => None,
            })
            .collect()
    }

    /// The positional parameters — [`Self::params`] without a trailing options
    /// bag. What [`Self::defaults`] aligns to the end of.
    #[must_use]
    pub fn positional(&self) -> &'static [CoreTy] {
        match self.options() {
            Some(_) => &self.params[..self.params.len() - 1],
            None => self.params,
        }
    }

    /// What the text of the positional parameter at `index` names —
    /// [`CoreTy::param_text`] of that parameter, aligned to [`Self::names`],
    /// and [`ParamText::Plain`] past the end. A variadic tail answers for its
    /// element. An option of a trailing bag is asked through its own
    /// [`CoreOption::ty`] instead, since it has no position.
    #[must_use]
    pub fn param_text(&self, index: usize) -> ParamText {
        match self.positional().get(index) {
            Some(CoreTy::Variadic(elem)) => elem.param_text(),
            Some(param) => param.param_text(),
            None => ParamText::Plain,
        }
    }
}

/// [`CoreMethod::written`]'s walk: every [`CoreTy::Written`] name reachable
/// from `ty`, appended to `found` in first-appearance order and never twice.
///
/// The wildcard arm is deliberate — [`CoreTy`] is `#[non_exhaustive]`, and a
/// variant that carries no nested type carries no variable either.
fn collect_written(ty: &CoreTy, found: &mut Vec<&'static str>) {
    match ty {
        CoreTy::Written(name) => {
            if !found.contains(name) {
                found.push(name);
            }
        }
        CoreTy::WrittenReturning(name, returns) => {
            collect_written(returns, found);
            if !found.contains(name) {
                found.push(name);
            }
        }
        CoreTy::Array(inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Keys(_, inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Iterated(inner)
        | CoreTy::StringHoles(inner, _)
        | CoreTy::PropertyPath(inner) => {
            collect_written(inner, found);
        }
        CoreTy::Union(members) | CoreTy::InstanceAt(_, members) => {
            for member in *members {
                collect_written(member, found);
            }
        }
        CoreTy::CallableSig(params, ret) => {
            for param in *params {
                collect_written(param, found);
            }
            collect_written(ret, found);
        }
        CoreTy::Options(options) => {
            for option in *options {
                collect_written(&option.ty, found);
            }
        }
        CoreTy::Shape(arms) => {
            for arm in *arms {
                for field in *arm {
                    collect_written(&field.ty, found);
                }
            }
        }
        _ => {}
    }
}

/// One `Core` class constant — `rule:classes/no-free-functions-or-constants`'s
/// "every constant is a class constant", which is what `Core\Math::PI`
/// replaces PHP's global `M_PI` with.
///
/// A constant is not a member with an arity, so it is a roster of its own on
/// [`CoreClass`] rather than a [`CoreTy`] variant: it has a *value* and no
/// signature, and nothing about it is resolved through the method table.
/// The value reuses [`Const`] — the same enum an omitted option's default is
/// written in — because the two want exactly the same thing, a literal the
/// compiler can materialize at the use site, and `rule:enums/no-class-machinery`'s "inlined at
/// every use site" rule for an enum case is the one this follows too: a
/// `Core` constant has no storage, no descriptor and no address.
#[derive(Clone, Copy, Debug)]
pub struct CoreConst {
    /// The constant's own name, `SCREAMING_SNAKE_CASE` per `rule:core-api/identifier-casing`.
    pub name: &'static str,
    /// Its declared type — what a `var $x = Core\Math::PI;` binding infers.
    ///
    /// A scalar wherever [`Self::value`] is a literal, and a
    /// [`CoreTy::Instance`] wherever it is a [`Const::Built`]:
    /// `Core\Time\Zone::UTC` and `Core\Cli\Color::RED` are constants that are
    /// *objects*, allocated at the use site by the call that variant names. The
    /// pairing is not free-form — `every_registered_constant_matches_its_declared_type`
    /// holds the two together, so a `Built` value under a scalar type is a test
    /// failure rather than a lowering that emits the wrong instruction.
    pub ty: CoreTy,
    /// Its value, inlined wherever the constant is written.
    pub value: Const,
    /// What the constant is, in one sentence of inline markdown — `rule:core-api/reference-card`'s card for a constant, which is this one field because a constant
    /// has a value and no signature. A plain string rather than an
    /// `Option<&'static …>` as [`CoreEnum::doc`] is, since a one-field card
    /// has nothing for a struct to hold: **empty means "not written yet"**,
    /// the same rule [`MethodDoc`] states, and `nvs meta --json` omits it.
    pub desc: &'static str,
}

/// One `Core` domain class — `rule:classes/no-free-functions-or-constants`'s "every callable is a class member,"
/// with `Core` as the reserved namespace.
///
/// Most are pure **namespaces**: a roster of static members, no state, and
/// nothing a program can hold a value of. A class that declares
/// [`Self::slots`] and [`Self::instance`] is the other kind — see
/// [`CoreTy::Instance`], which owns what a `Core`-owned instance is and what it
/// is not.
#[derive(Clone, Copy, Debug)]
pub struct CoreClass {
    /// The fully-qualified name, backslash-separated exactly as written in
    /// source (`Core\Arr`).
    pub name: &'static str,
    /// Its **static** members — `Core\Arr::count`,
    /// reached through the class name and nothing else.
    pub methods: &'static [CoreMethod],
    /// Its **instance** members — `$match->text()`,
    /// reached through a value and nothing else.
    ///
    /// A separate roster rather than a flag on [`CoreMethod`] because the two
    /// differ in *shape*, not only in reachability: an instance member's
    /// receiver is implicit, so it is absent from [`CoreMethod::params`] and
    /// present in argument slot 0 at the ABI, exactly the way a compiled Novis
    /// method's is. Empty for every namespace class, which is most of them.
    pub instance: &'static [CoreMethod],
    /// One name per field slot an instance of this class holds, in slot order
    /// — the layout `nvs-stdlib` builds an instance against and the helper
    /// bodies read back by index.
    ///
    /// Named rather than merely counted so the one file that writes a slot and
    /// the one that reads it agree on more than a number. Empty for a namespace
    /// class. Nothing outside this crate reads it: a program reaches a slot
    /// only through [`Self::properties`].
    pub slots: &'static [&'static str],
    /// The read-only properties a program reads off an instance —
    /// `$class->name` on a `Core\Program\FoundClass` row. Each names one of
    /// [`Self::slots`], and a write to one does not compile, under the code a
    /// write to any read-only property gets. Completion and hover read this
    /// roster as they read [`Self::instance`].
    ///
    /// `Core\Program\FoundClass` is the only class that fills it
    /// (`rule:programs/classes`), so every other class carries an empty slice
    /// and pays nothing.
    pub properties: &'static [CoreProperty],
    /// Its constants — empty for a class that has none, which is most of them.
    pub constants: &'static [CoreConst],
    /// Its own card, or `None` for a class that landed before classes carried
    /// one — the same seam [`CoreMethod::doc`] is. A completion list shows
    /// the card's `short` beside the class's name, which is the one place a
    /// reader meets a class before its members.
    pub doc: Option<&'static ClassDoc>,
}

/// One read-only property of a `Core` instance — [`CoreClass::properties`].
///
/// The name is also the slot it reads: it is one of [`CoreClass::slots`],
/// and `a_core_property_names_one_of_its_slots` holds that.
#[derive(Clone, Copy, Debug)]
pub struct CoreProperty {
    /// The property's name, `camelCase`, as a program writes it after `->`.
    pub name: &'static str,
    /// Its type, over the class's own [`GENERIC_CLASSES`] parameters where it
    /// names one.
    pub ty: CoreTy,
    /// Its card: what the value is, in one or two sentences
    /// (`rule:core-api/reference-card`). Empty means "not written yet".
    pub desc: &'static str,
}

/// One class's reference documentation — `rule:core-api/reference-card`'s
/// card for the class itself, above the cards its members carry.
///
/// One field, because a class has no signature: what it is for, in one or two
/// sentences, written for the reader of a completion list who has not opened
/// the class's page yet. The members say what each of them does; this says
/// why the class exists.
#[derive(Clone, Copy, Debug)]
pub struct ClassDoc {
    /// What the class is for, in one or two sentences.
    pub short: &'static str,
}

/// The hand-written intro pages under `docs/reference/core/`, compiled in by
/// `build.rs` as `(class, body)` rows — the one place the pages are read, so a
/// page is compiled in the day it is written and never copied into Rust by
/// hand. [`CoreClass::intro`] reads it; `bun nv reference` and the website
/// keep reading the `.md` files.
mod intros {
    include!(concat!(env!("OUT_DIR"), "/intros.rs"));
}

impl CoreClass {
    /// Looks one of this class's constants up by name.
    #[must_use]
    pub fn constant(&self, name: &str) -> Option<&'static CoreConst> {
        self.constants.iter().find(|found| found.name == name)
    }

    /// This class's intro page — `docs/reference/core/<Class>.md` below its
    /// front matter — or `None` for a class nobody has written one for.
    ///
    /// Shown under the card's `short` by a class hover and at the head of the
    /// class's stub. It is prose in the repository's own voice, rendered as it
    /// is written: the page is the website's, and rewriting one is the page's
    /// business rather than a renderer's. It is a lookup in the table
    /// `build.rs` generates rather than a field on every class literal, so no
    /// class carries a hand-typed path to its own page, and a page is compiled
    /// in the build after it is written.
    #[must_use]
    pub fn intro(&self) -> Option<&'static str> {
        intros::INTROS
            .iter()
            .find(|(name, _)| *name == self.name)
            .map(|(_, text)| *text)
    }
}

impl CoreClass {
    /// Every member this class declares, static then instance — what a
    /// consumer that only cares about "the code behind a name" iterates, so
    /// neither roster can be forgotten at one of them.
    pub fn members(&self) -> impl Iterator<Item = &'static CoreMethod> {
        self.methods.iter().chain(self.instance)
    }

    /// The index of the slot named `slot`, for a helper body reading an
    /// instance's own state back.
    ///
    /// # Panics
    ///
    /// Panics naming the slot if this class declares none by that name — both
    /// halves are in this crate, so that is a build-time oversight rather than
    /// anything a program can cause.
    #[must_use]
    pub fn slot(&self, slot: &str) -> usize {
        self.slots
            .iter()
            .position(|found| *found == slot)
            .unwrap_or_else(|| panic!("{} declares no `{slot}` slot", self.name))
    }
}

/// Every `Core` class the compiler knows. `crate::classes` is rendered from the
/// `// rank: N` line above each class's `CoreClass` const.
pub use crate::classes::CLASSES;

/// Every member of a capability-bearing class, and which capability it needs,
/// with `None` for a member that needs none
/// (`rule:security/capability-declaration-is-one-table`).
///
/// This table and [`NEEDS_NONE`] together cover every class in [`CLASSES`],
/// and each class is on exactly one of them. A class is here when any one of
/// its members reaches a door, and then every one of its members has a row. A
/// class is on [`NEEDS_NONE`] when none of its members reaches a door, and then
/// it has one row there with the reason. A class on neither list fails
/// `every_core_class_has_capability_rows_or_a_reason_for_none`, so a new class
/// cannot arrive unclassified. There is no third list and no exception.
///
/// One table and not a field on every member row, because "what can this
/// runtime do to my machine" is a question whose whole answer should be one
/// screen of one file. Spread across the class tables of every module it would
/// be one grep per module and a judgement about whether you found them all.
///
/// **Nothing reads this at run time.** `nvs meta` renders it, the reference
/// documentation prints it beside a member's card (`rule:core-api/reference-card`),
/// `rule:testing/capability-completeness-test` reads it, and the checker reads
/// it through [`crate::cap::needs`] to hold a call site to its namespace's
/// grants (`rule:security/authority-is-the-enclosing-namespace`). The
/// operator's grant is `nvs_runtime::capability::require`, called inside the
/// door that performs the effect, and that function never looks here.
///
/// Entries are `(class, member, Option<capability>)`, by the spellings
/// [`CoreClass::name`] and [`CoreMethod::name`] use;
/// `every_capability_entry_names_a_member` fails on one naming neither. A member
/// whose door asks a different capability by its argument, such as
/// `Core\IO::open` by its mode, has one row for each, and a call to it needs
/// all of them. A `None` row is a member's only row.
///
/// **A row is checked against the doors, not trusted.** A row that understated
/// its door would let a namespace call a member it was not granted, so
/// `every_door_names_the_capability_its_member_declares` holds every door's
/// `Cap` to its member's rows, and `no_class_with_a_reason_for_none_calls_a_door`
/// holds every class on [`NEEDS_NONE`] to no door at all. Nothing in this crate
/// reaches the operating system except through a door, which
/// `nvs_stdlib_reaches_the_os_only_through_the_gate` holds. There is no count
/// here: `nvs meta` renders the table itself.
///
/// **A `None` row is a declaration, not an exemption**
/// (`rule:testing/capability-completeness-test`). Once a class is a door, its
/// other members are either unclassified or classified as reaching nothing, and
/// a `None` row is how the second kind says so, in the same table under the
/// same review. A `None` row grants nothing, because no row grants anything.
///
/// The `fs.read`/`fs.write` split is the filesystem's own and not a finer one:
/// asking a file's size is reading it, and removing a file is writing it, so
/// neither gets a capability of its own to be granted separately from the
/// effect it already implies. `within` is `fs.read` by the same reading:
/// resolving a name follows the symlinks and reads the directories above it,
/// which is what a program that could resolve an ungranted path would be
/// enumerating.
///
/// [`OWN_FILE_READS`] names the members of this table a package may call on
/// its own files with no grant.
pub const CAPABILITIES: &[(&str, &str, Option<nvs_config::Cap>)] = &[
    // `Core\Response::sendFile` is the one member outside `Core\IO` that opens a
    // file, and it is `fs.read` for the reading below rather than for a weaker
    // one of its own: the member resolves a name and opens what is at it, which
    // is what `Core\IO::read` does, and answering with the bytes instead of
    // returning them changes nothing about the authority that was exercised. A
    // program that may not read a path may not send it either.
    (
        crate::response::NAME,
        "sendFile",
        Some(nvs_config::Cap::FsRead),
    ),
    // The rest of this class reaches nothing: a body member writes into the
    // response its own request is answering, and `setStatus`, `setHeader`,
    // `redirect` and `addCookie` declare a word onto the context that request
    // ends on. The bytes go to a peer the server already accepted, so there is
    // no name resolved, no socket opened and no process started — which is why
    // `sendFile` above is the row worth reading twice, being the one that leaves
    // the response and reaches the machine.
    (crate::response::NAME, "sendHtml", None),
    // The process environment is `env`: the operator chose it for the application,
    // and a package holds it only where its grant line names it. `mode` and
    // `context` read no variable.
    (r"Core\Env", "get", Some(nvs_config::Cap::Env)),
    (r"Core\Env", "secret", Some(nvs_config::Cap::Env)),
    (r"Core\Env", "all", Some(nvs_config::Cap::Env)),
    (r"Core\Env", "mode", None),
    (r"Core\Env", "context", None),
    // A deployment credential is `env` whichever member returns it. `secret` returns
    // a `[secrets]` value, and `get` returns a secret directive's value, such as
    // `db.main.password`, unredacted. Its door asks `env` only for such a key, but a
    // package line is asked per member, so every `get` from a package needs it.
    // `all` renders each secret directive as `[redacted]`, and `setting` reads
    // `[settings]` alone, so neither returns a credential. `set` and `restore`
    // change the request's own overlay and reach nothing outside it.
    (r"Core\Config", "get", Some(nvs_config::Cap::Env)),
    (r"Core\Config", "secret", Some(nvs_config::Cap::Env)),
    (r"Core\Config", "all", None),
    (r"Core\Config", "setting", None),
    (r"Core\Config", "set", None),
    (r"Core\Config", "restore", None),
    (crate::response::NAME, "sendJson", None),
    (crate::response::NAME, "sendText", None),
    (crate::response::NAME, "sendBytes", None),
    (crate::response::NAME, "startStream", None),
    (crate::response::NAME, "setStatus", None),
    // A flag on the request's own context, like `setStatus`' number.
    (crate::response::NAME, "sendSlotted", None),
    (crate::response::NAME, "setHeader", None),
    (crate::response::NAME, "redirect", None),
    (crate::response::NAME, "addCookie", None),
    (crate::io::NAME, "read", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "write", Some(nvs_config::Cap::FsWrite)),
    // Adding to a file is writing it, and the split above has nothing finer to
    // offer: a grant that let a program extend a file but not replace it would
    // be a promise about the bytes already there that no filesystem keeps.
    (crate::io::NAME, "append", Some(nvs_config::Cap::FsWrite)),
    (
        crate::io::NAME,
        "writeStream",
        Some(nvs_config::Cap::FsWrite),
    ),
    (crate::io::NAME, "exists", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "isFile", Some(nvs_config::Cap::FsRead)),
    (
        crate::io::NAME,
        "isDirectory",
        Some(nvs_config::Cap::FsRead),
    ),
    (crate::io::NAME, "isReadable", Some(nvs_config::Cap::FsRead)),
    // `fs.write` and not `fs.read`, which is the one place this table's split
    // is decided by what a question is *about* rather than by what its member
    // does: `isWritable` performs no write and asks about nothing else, so a
    // program granted only reads may not ask it. `capability::writable`'s own
    // doc is the home of that reading.
    (
        crate::io::NAME,
        "isWritable",
        Some(nvs_config::Cap::FsWrite),
    ),
    (crate::io::NAME, "size", Some(nvs_config::Cap::FsRead)),
    // The same reading as `size`: a modification time is metadata, and a
    // program that can learn when a path it was never granted last changed can
    // watch a directory it may not open.
    (crate::io::NAME, "modifiedAt", Some(nvs_config::Cap::FsRead)),
    // One row for the member that answers every one of the questions above at
    // once, and the same capability each of them needs — a `stat` is one read
    // whether the caller wanted one field of it or four.
    (crate::io::NAME, "metadata", Some(nvs_config::Cap::FsRead)),
    // Enumeration is a read of one path — the directory itself — and never a
    // grant over what the listing names. `capability::read_dir`'s own doc is
    // the home of that reading, and of why it is a door rather than a widening
    // of `exists`.
    (crate::io::NAME, "list", Some(nvs_config::Cap::FsRead)),
    // The same grant for the same door, declared once here and asked for every
    // directory the walk enters: this table names the authority a member
    // exercises, not the number of times it exercises it.
    (crate::io::NAME, "walk", Some(nvs_config::Cap::FsRead)),
    // Resolving a name reads the directories above it, so `fs.read` and not
    // nothing: a program that can resolve a path it was never granted can
    // learn which of that path's components exist.
    (
        crate::io::NAME,
        "canonicalize",
        Some(nvs_config::Cap::FsRead),
    ),
    // `copy` reads one path and writes another, so it has a row for each, as
    // `open` does for its `ReadWrite` mode. The door checks both, and it is the
    // door a refusal comes from.
    (crate::io::NAME, "copy", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "copy", Some(nvs_config::Cap::FsWrite)),
    // `move` is `fs.write` on both ends and not `copy`'s pair: taking the
    // source away is destroying it.
    (crate::io::NAME, "move", Some(nvs_config::Cap::FsWrite)),
    (
        crate::io::NAME,
        "makeDirectory",
        Some(nvs_config::Cap::FsWrite),
    ),
    (crate::io::NAME, "remove", Some(nvs_config::Cap::FsWrite)),
    (
        crate::io::NAME,
        "removeDirectory",
        Some(nvs_config::Cap::FsWrite),
    ),
    (
        crate::io::NAME,
        "createTemporaryDirectory",
        Some(nvs_config::Cap::FsWrite),
    ),
    (crate::io::NAME, "within", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "readText", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "readBytes", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "lines", Some(nvs_config::Cap::FsRead)),
    // The one member whose capability its *argument* decides: `fs.read` for
    // `FileMode::Read`, `fs.write` for `Write` and `Append`, and both for
    // `ReadWrite`. So it has a row for each, and a call to it needs both: the
    // checker sees a call and not its mode, and a namespace granted `fs.write`
    // alone must not read through `ReadWrite`. The enforcement is
    // `nvs_runtime::capability::open`, which asks per mode; this is the
    // declaration, and `rule:security/capability-check-at-the-door` is why the two are separate.
    (crate::io::NAME, "open", Some(nvs_config::Cap::FsRead)),
    (crate::io::NAME, "open", Some(nvs_config::Cap::FsWrite)),
    // The one member of this class that opens nothing and resolves no name:
    // standard input is a descriptor the process was started holding, so
    // `rule:security/capability-check-at-the-door` has no door to put a check
    // at — the same reading as the handle members below, one step earlier,
    // since here there was never even a path.
    // A grant would be a boolean over an authority the invoker already
    // exercised by running the program with its input attached.
    (crate::io::NAME, "stdin", None),
    // The byte half of `stdin`, over the same descriptor, for the same reason.
    (crate::io::NAME, "stdinStream", None),
    // `Core\IO\File`'s members need no row of their own: the descriptor was
    // checked when `open` produced it, which `capability::open_read`'s own doc
    // states as the reason a door hands back a handle at all. A `None` row here
    // is the declaration that says so, per this table's own docs — and it is
    // one row per member rather than one for the class precisely so that a
    // member added later cannot inherit the answer without being asked.
    // `Core\IO\Metadata`'s four members reach nothing at all: the `stat` that
    // built the value was checked when `Core\IO::metadata` asked, and each member
    // here is a slot read over the answer it already holds. That is the same
    // shape as the handle rows below — the check happened where the value was
    // produced — and the reason a snapshot is worth having.
    (crate::io::METADATA_NAME, "size", None),
    (crate::io::METADATA_NAME, "modifiedAt", None),
    (crate::io::METADATA_NAME, "isFile", None),
    (crate::io::METADATA_NAME, "isDirectory", None),
    (crate::io::FILE_NAME, "read", None),
    (crate::io::FILE_NAME, "readBytes", None),
    (crate::io::FILE_NAME, "readLine", None),
    (crate::io::FILE_NAME, "write", None),
    (crate::io::FILE_NAME, "seek", None),
    (crate::io::FILE_NAME, "tell", None),
    // `truncate` is where that reading is worth stating out loud, because it is
    // the one member of this class that destroys data the handle never wrote:
    // the answer is still the descriptor's, since re-checking the *path* would
    // check a name that may since have been renamed away from the file being
    // resized. A handle opened `Read` has no such proof and the operating system
    // refuses it, which is `nvs_core_io_file_truncate`'s own doc.
    (crate::io::FILE_NAME, "truncate", None),
    (crate::io::FILE_NAME, "flush", None),
    // `lock` reaches no further than the descriptor either, and reaches *less*
    // far than `write`: it changes nothing about the file's contents, which is
    // why a handle opened `Read` may take one.
    (crate::io::FILE_NAME, "lock", None),
    (crate::io::FILE_NAME, "close", None),
    // `rule:security/process-exec-capability`: starting a program is deny-by-default and path-scoped, the
    // same shape `script.spawn` already has. `Core\Process\Result`'s three
    // members need no row — the child has exited by the time one exists, and a
    // slot read performs no effect.
    (
        crate::process::NAME,
        "run",
        Some(nvs_config::Cap::ProcessExec),
    ),
    // `spawn` reaches the same door on the same terms — it differs from `run`
    // only in not waiting, and a program that may not start a child may not
    // start one it intends to stream either. `Core\Process\Handle`'s five
    // members need no row for `Core\Process\Result`'s reason once over: the
    // child was checked when `spawn` produced it, and reading a pipe it already
    // owns reaches nothing a second grant could scope.
    (
        crate::process::NAME,
        "spawn",
        Some(nvs_config::Cap::ProcessExec),
    ),
    // `rule:http-server/allow-url-pins-the-address` and `rule:security/net-address-policy`: approving a URL resolves its host, which is an effect,
    // and the grant is host-scoped. The address policy behind the same door is
    // not a second capability — it is deny-by-default and applies to every
    // grant, which is why it is a table in `nvs_config::capability` rather than
    // a row here.
    (
        crate::http::NAME,
        "allowUrl",
        Some(nvs_config::Cap::NetConnect),
    ),
    // A method's name is text the roster already has, and producing it
    // reaches nothing.
    (crate::http::NAME, "methodName", None),
    // Every `Core\Http\Client` member takes its URL as a string or as the
    // `Core\Http\Target` `allowUrl` returned, and a string is pinned at the call
    // with no `allowUrl` before it, so each member is a door of its own. The row
    // is on the member and not on the string arm alone: the checker reads a row
    // per member, and a namespace handed a `Target` it could not have approved
    // itself sends nothing either. That keeps a package's grant line a bound on
    // every host it reaches (`rule:security/package-authority-is-granted-one-line-at-a-time`).
    (
        crate::http::CLIENT_NAME,
        "get",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "post",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "put",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "patch",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "delete",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "head",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "request",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "openStream",
        Some(nvs_config::Cap::NetConnect),
    ),
    (
        crate::http::CLIENT_NAME,
        "openSocket",
        Some(nvs_config::Cap::NetConnect),
    ),
    // `fs.read` and at the constructor rather than at the send: naming a file as
    // a body is what decides which file leaves the process, and the split above
    // makes measuring one a read of it. The framing asks the same door again
    // when it opens the file, so the grant covers both the name and the octets.
    (
        crate::http::PART_NAME,
        "file",
        Some(nvs_config::Cap::FsRead),
    ),
    // Octets the program is already holding reach nothing, and the declaration
    // is what says so — a class is a door once any one of its members is one.
    (crate::http::PART_NAME, "bytes", None),
    // `rule:security/net-listen-is-a-separate-grant-from-net-connect`: the two
    // rows below are the whole of that rule in this table. Which grant a door
    // asks is decided by what the program is *doing* and never by the transport
    // it does it over, so reaching outward names `net.connect` and binding names
    // `net.listen` — and neither widens the other, which is what makes them two
    // rows rather than one with a wider grant in it. The address policy behind
    // the first is not a third row for `allowUrl`'s reason: it is deny-by-default
    // over every grant, and it deliberately does not apply to the second at all.
    (
        crate::net::NAME,
        "connect",
        Some(nvs_config::Cap::NetConnect),
    ),
    (crate::net::NAME, "listen", Some(nvs_config::Cap::NetListen)),
    // A bind is a bind whatever transport is bound at it: what decides the
    // grant is what the program is doing, not the protocol it does it over.
    (
        crate::net::NAME,
        "bindDatagram",
        Some(nvs_config::Cap::NetListen),
    ),
    // `rule:config/net-local-is-named-and-not-on-the-roster`: a program-supplied
    // socket path is `net.local` at **both** ends, which is why these two rows
    // name one grant between them. It is not `net.connect` widened to admit a
    // path — that grant's character is the address policy it carries, and a path
    // has no address for the policy to read — and it is not `net.listen` for the
    // bind, because the question a path asks is which path, not which endpoint.
    (
        crate::net::NAME,
        "connectLocal",
        Some(nvs_config::Cap::NetLocal),
    ),
    (
        crate::net::NAME,
        "listenLocal",
        Some(nvs_config::Cap::NetLocal),
    ),
    // `Core\Net\Stream`'s and `Core\Net\Listener`'s members need no grant of
    // their own, and these `None` rows are the declaration that says so —
    // `Core\IO\File`'s rows one class over are the same reading. The socket was
    // checked where it was opened, which is what makes a door hand back a
    // handle at all; `accept` is the one worth reading twice, since a connection
    // arriving is not this program reaching anywhere, and asking `net.connect`
    // of a peer's address would make a granted listener unable to serve anyone
    // outside its *outbound* grant.
    (crate::net::STREAM_NAME, "read", None),
    (crate::net::STREAM_NAME, "write", None),
    (crate::net::STREAM_NAME, "close", None),
    (crate::net::LISTENER_NAME, "accept", None),
    (crate::net::LISTENER_NAME, "port", None),
    (crate::net::LISTENER_NAME, "close", None),
    // `Core\Net\Datagram` is the one handle class here with a member declaring a
    // grant of its own, and it is not an exception to the reading above but the
    // same reading applied: a datagram socket is bound and never connected, so
    // the outbound address is named at the send rather than at the opening, and
    // `rule:security/net-address-policy` says that is where it is asked about.
    // The other three reach nothing the bind had not already granted.
    (
        crate::net::DATAGRAM_NAME,
        "send",
        Some(nvs_config::Cap::NetConnect),
    ),
    (crate::net::DATAGRAM_NAME, "receive", None),
    (crate::net::DATAGRAM_NAME, "port", None),
    (crate::net::DATAGRAM_NAME, "close", None),
    // A received message is three values already in hand: nothing it answers
    // reaches anything, and there is no socket behind it to reach with.
    (crate::net::MESSAGE_NAME, "payload", None),
    (crate::net::MESSAGE_NAME, "host", None),
    (crate::net::MESSAGE_NAME, "port", None),
    // `rule:core-api/two-cache-tiers`: the shared tier is a real store over the network, and
    // `shared()` is the door — it dials the store the deployment configured, while
    // `Core\Cache\Store`'s two operations run on what it opened and so declare
    // nothing. The grant is `cache.shared` and not `net.connect`
    // for `mail.send`'s reason two classes over and by the same authority
    // (`rule:config/cache-shared-is-the-grant-over-the-configured-store`): the
    // endpoint is one an operator wrote into root-owned configuration, so it is
    // pre-approved, and a grant naming the *store* stays true when a deployment
    // moves it.
    (
        crate::cache::NAME,
        "shared",
        Some(nvs_config::Cap::CacheShared),
    ),
    // And the tier that stays in the process declares `None`, which is the
    // asymmetry these rows exist to state: a tier that leaves the process has a
    // door, and one that cannot has nothing to put a door on. The memory tier is
    // one map every core of the serving process shares
    // (`rule:concurrency/the-memory-tier-is-one-store-per-process`), so nothing
    // leaves the process, no name is resolved and no file is opened, and
    // `rule:security/capability-question-is-grant-and-scope` has no door to check
    // at. What is left to bound is footprint, which `[cache.memory] max_size`
    // bounds and a boolean grant would not: a grant would price caching anything
    // as an authority question every deployment then has to answer, and still
    // not bound a byte.
    (crate::cache::NAME, "memory", None),
    // `rule:core-classes/ratelimit-two-members` and `rule:core-classes/ratelimit-unreachable-store-throws` write `Core\RateLimit::consume` standing alone, so it
    // is its own door onto the same store rather than something that has to
    // follow a `Core\Cache::shared()`: it reads the same directive, asks for the
    // same `cache.shared` grant and reuses the same per-core socket.
    // `Core\RateLimit\Decision`'s four readers need no row — the store has
    // answered by the time one exists, and a slot read performs no effect,
    // exactly as `Core\Process\Result`'s three members do.
    (
        crate::ratelimit::NAME,
        "consume",
        Some(nvs_config::Cap::CacheShared),
    ),
    // `rule:core-classes/ratelimit-two-members`'s other member, and the same asymmetry one class over:
    // `consumeLocally`'s state is the serving process's own memory, so it is
    // `Core\Cache`'s memory tier by construction — the row above it is
    // `cache.shared` because a coherent limiter is a store on the network, and
    // this one is `None` because an approximate one is a map in this process. It
    // is bounded by the same cap for the same reason, since it is the same store.
    (crate::ratelimit::NAME, "consumeLocally", None),
    // `rule:errors/log-write`'s writer, and the third `None` here — declared rather than
    // left off because "writing a log" is exactly the kind of effect a reader
    // expects a door on, and the answer has to be somewhere they will look.
    // The record goes where the operator's `[log] target` says
    // (`rule:errors/engine-floor`): the program's own output stream, a
    // `file:<path>` or `syslog`. The program chooses the record and never the
    // place, so there is no name of its own for a capability to judge.
    (crate::log::NAME, "write", None),
    // `rule:security/optional-capability-degrades`'s query, and the fourth `None`: the member whose whole
    // subject is capabilities is the one that needs none. It reads the table a
    // door would read and answers a `bool` — no name is resolved, no file is
    // opened and nothing leaves the process, so `rule:security/capability-question-is-grant-and-scope` has no door to put
    // a check at, exactly as `Core\Cache::memory` above. Requiring a grant
    // to ask about grants would also close the shape
    // `rule:security/optional-capability-degrades` opened: a package that
    // declared `fs.write` optional would need a second capability before it
    // could find out whether it had the first.
    (crate::cap::NAME, "has", None),
    // `rule:programs/framework-core-half`'s transport half, granted the way `rule:core-classes/db-capabilities` grants a
    // database: by the *name* of the block, never by the host inside it. That is
    // what makes the row `mail.send` rather than `net.connect` — a `net.connect`
    // grant is a claim about hosts a program may reach, and this member reaches
    // no host a program can name. [`crate::mail`]'s module doc is the home of
    // why the address is not additionally pinned.
    (crate::mail::NAME, "send", Some(nvs_config::Cap::MailSend)),
    // `preview` builds the message `send` would send and returns it. It opens no
    // connection and reads no file: an attachment's file was read when the
    // `Core\Mail\Attachment` was made, under that member's own row.
    (crate::mail::NAME, "preview", None),
    // `Core\Mail\Attachment` is a door because two of its constructors read a
    // file, and a file is `fs.read`'s, for `Core\IO::open`'s reason. The two
    // that take bytes and the readers compute over what the instance holds.
    (
        crate::mail::ATTACHMENT_NAME,
        "fromFile",
        Some(nvs_config::Cap::FsRead),
    ),
    (crate::mail::ATTACHMENT_NAME, "fromBytes", None),
    (
        crate::mail::ATTACHMENT_NAME,
        "inlineFile",
        Some(nvs_config::Cap::FsRead),
    ),
    (crate::mail::ATTACHMENT_NAME, "inlineBytes", None),
    (crate::mail::ATTACHMENT_NAME, "src", None),
    (crate::mail::ATTACHMENT_NAME, "name", None),
    (crate::mail::ATTACHMENT_NAME, "type", None),
    (crate::mail::ATTACHMENT_NAME, "bytes", None),
    (crate::mail::ATTACHMENT_NAME, "isInline", None),
    // `rule:core-classes/db-capabilities`'s split. `db.connect` names *blocks* and not hosts, for
    // `mail.send`'s reason and by the same authority: the endpoint is one an
    // operator wrote into root-owned configuration. `db.open`'s targets are
    // program-supplied and reach `rule:http-server/allow-url-pins-the-address`'s address policy in full, which is
    // the whole difference between the two grants — and why they are two.
    (crate::db::NAME, "connect", Some(nvs_config::Cap::DbConnect)),
    (crate::db::NAME, "open", Some(nvs_config::Cap::DbOpen)),
    // A program-supplied SQLite file is the file rule's, so `open` reads it
    // under `fs.read`, and a call needs both rows for `Core\IO::open`'s reason.
    (crate::db::NAME, "open", Some(nvs_config::Cap::FsRead)),
    // The two connectionless members reach no effect at all: they are pure
    // functions of their arguments, and the `None` rows are what make this
    // table's claim total rather than "all but a list".
    (crate::db::NAME, "inList", None),
    (crate::db::NAME, "quoteIdentifier", None),
    // `statementCount` reads one counter on the request's own context. It
    // reaches no database and no other request.
    (crate::db::NAME, "statementCount", None),
    // `rule:core-classes/db-capabilities`'s split again, for a directory: `connect`
    // reaches a block an operator wrote, and `open` a server the program names.
    (
        crate::ldap::NAME,
        "connect",
        Some(nvs_config::Cap::LdapConnect),
    ),
    (crate::ldap::NAME, "open", Some(nvs_config::Cap::LdapOpen)),
    // A mailbox, by the block's name alone, as `Core\Ldap::connect` opens a directory.
    // A `directory` block asks `fs.read` and `fs.write` for its folder too, and has
    // no row for them: the operator's block names the folder, and a row would ask the
    // file grants of a namespace that only talks to a mail server. The same is true
    // of `Core\FileTransfer::open` below.
    (
        crate::imap::NAME,
        "open",
        Some(nvs_config::Cap::ImapConnect),
    ),
    // A file server, by the block's name alone, as `Core\Imap::open` opens a mailbox.
    (
        crate::file_transfer::NAME,
        "open",
        Some(nvs_config::Cap::FileTransferConnect),
    ),
    // `rule:core-classes/schema-apply-capability`'s split, and the reason `Core\Db\Schema` is a
    // capability-bearing class at all: reaching a database is not permission to
    // change its shape. `db.schema` gates whether this program may issue DDL to
    // the named block, which is a different question from `db.connect`'s "may
    // it reach that block" — a deployment grants the first to a migration entry
    // point and the second to everything.
    (
        crate::db::SCHEMA_NAME,
        "applySafe",
        Some(nvs_config::Cap::DbSchema),
    ),
    (
        crate::db::SCHEMA_NAME,
        "applyIncludingRisky",
        Some(nvs_config::Cap::DbSchema),
    ),
    // The other three reach no effect this table has anything to say about.
    // `planAgainst` does reach the database — it issues two catalog queries
    // (`rule:core-classes/schema-introspection`) — and still declares `None`,
    // because the grant that let it reach that database was asked for at
    // `Core\Db::connect`, and `rule:core-classes/schema-apply-capability` says
    // nothing about computing a plan is privileged. The two
    // conversions touch nothing at all.
    (crate::db::SCHEMA_NAME, "planAgainst", None),
    (crate::db::SCHEMA_NAME, "fromArray", None),
    (crate::db::SCHEMA_NAME, "toArray", None),
    // `rule:concurrency/queue-members`'s four, beside
    // `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s removal.
    // `push` names a script that a worker later runs as an isolate of its own,
    // so it needs `script.spawn`, as `spawn script` does
    // (`rule:security/script-spawn-capability`). The worker's door asks the
    // operator's grant for the script's path when the job runs. The other three
    // read or release what the caller already holds a receipt for, and need
    // nothing. Removal destroys the record that work existed, so it is asked
    // about on the queue the receipt carries, which is
    // `rule:core-classes/db-capabilities`' shape and not `net.connect`'s: the
    // database behind it was granted at `[queue] connection` already.
    (
        crate::queue::NAME,
        "push",
        Some(nvs_config::Cap::ScriptSpawn),
    ),
    (crate::queue::NAME, "status", None),
    (crate::queue::NAME, "cancel", None),
    (crate::queue::NAME, "stats", None),
    (
        crate::queue::NAME,
        "delete",
        Some(nvs_config::Cap::QueuePurge),
    ),
    (
        crate::queue::NAME,
        "purge",
        Some(nvs_config::Cap::QueuePurge),
    ),
    // The operator's two readers and movers of other jobs, under the same grant:
    // `jobs` returns every listed job's receipt, which `cancel` and `delete`
    // act on, and `retry` changes a dead job's record.
    (
        crate::queue::NAME,
        "jobs",
        Some(nvs_config::Cap::QueuePurge),
    ),
    (
        crate::queue::NAME,
        "retry",
        Some(nvs_config::Cap::QueuePurge),
    ),
    // `Core\Queue\Stats`' counters read slots off a record the statement already
    // answered, and `Core\Queue\Id`'s row is not here because it has no member at
    // all — both are `Core\Process\Result`'s reading one class over.
    (crate::queue::STATS_NAME, "pending", None),
    (crate::queue::STATS_NAME, "claimed", None),
    (crate::queue::STATS_NAME, "attempts", None),
    (crate::queue::STATS_NAME, "deadLettered", None),
    (crate::queue::STATS_NAME, "deadAttempts", None),
    (crate::queue::STATS_NAME, "nonTransactional", None),
    // `rule:programs/framework-core-half`'s storage half, and the rows that make its "over `rule:core-api/tier-placement`'s
    // existing `fs.*` capabilities" true: the same two grants `Core\IO` above
    // declares, asked about the path the disk's root and the object's key
    // resolve to. There is deliberately no `storage.*` capability — a second
    // grant over one door is the shape where a deployment is tightened in one
    // of them and stays open through the other, which [`crate::storage`]'s
    // module doc is the home of.
    (crate::storage::NAME, "put", Some(nvs_config::Cap::FsWrite)),
    (crate::storage::NAME, "get", Some(nvs_config::Cap::FsRead)),
    (
        crate::storage::NAME,
        "delete",
        Some(nvs_config::Cap::FsWrite),
    ),
    // Reading the disk's root as a directory, which is a read of it and not a
    // fifth grant: enumerating is the question `fs.read` already answers about
    // a path, and `nvs_runtime::capability::exists`' own doc is where that
    // reading is argued.
    (crate::storage::NAME, "list", Some(nvs_config::Cap::FsRead)),
    // `Core\Zip` is a door because one of its four members writes files, and
    // the other three then declare what they reach, which is nothing: an archive
    // is octets, an upload or a file the program already holds open, so listing
    // it and reading or streaming one entry out of it touch no path at all. `extract` declares `fs.write` for the
    // effect it has, and `fs.read` for the destination as well, because
    // resolving a name is reading the directories above it — the reading this
    // table's own `within` row already takes.
    (crate::zip::NAME, "entries", None),
    (crate::zip::NAME, "read", None),
    (crate::zip::NAME, "stream", None),
    (crate::zip::NAME, "extract", Some(nvs_config::Cap::FsRead)),
    (crate::zip::NAME, "extract", Some(nvs_config::Cap::FsWrite)),
    // `createForFile` creates its part file and, at `finish`, renames it to
    // the path, both writes. The writer's own members write to the file the
    // door already opened, as `Core\IO\File::write` does, and `finish`'s
    // rename asks the door again.
    (
        crate::zip::NAME,
        "createForFile",
        Some(nvs_config::Cap::FsWrite),
    ),
    // `createForDownload` writes to this request's response, which every
    // request may do, as `Core\Response::startStream` does.
    (crate::zip::NAME, "createForDownload", None),
    (crate::zip::WRITER_NAME, "add", None),
    (crate::zip::WRITER_NAME, "finish", None),
    // `rule:concurrency/an-upgrade-is-spawn-shaped`: each `upgrade` names a
    // script, or a static method, that the connection runs as a root isolate,
    // so it needs `script.spawn` as `spawn script` does. Its door is
    // `nvs_runtime::script::resolve`, reached through `socket::entry_program`.
    // The other members read or write the connection this program already
    // runs in, and reach nothing outside it. `Core\Sse::startStream` keeps this
    // request's own handler, so it starts no script.
    (
        crate::socket::NAME,
        "upgrade",
        Some(nvs_config::Cap::ScriptSpawn),
    ),
    (crate::socket::NAME, "current", None),
    (crate::socket::NAME, "receive", None),
    (crate::socket::NAME, "send", None),
    (crate::socket::NAME, "sendBytes", None),
    (
        crate::sse::NAME,
        "upgrade",
        Some(nvs_config::Cap::ScriptSpawn),
    ),
    (crate::sse::NAME, "startStream", None),
    (crate::sse::NAME, "current", None),
    (crate::sse::NAME, "receive", None),
    (crate::sse::NAME, "send", None),
    (crate::sse::NAME, "setRetryDelay", None),
    // `Core\WebPush::send` posts to the endpoint a browser wrote, so it is the
    // client's own door: the host is pinned under `net.connect` and the address
    // policy, as for `Core\Http\Client::post`. Reading a subscription and the
    // public half of a key reach nothing.
    (crate::webpush::NAME, "subscription", None),
    (crate::webpush::NAME, "applicationServerKey", None),
    (
        crate::webpush::NAME,
        "send",
        Some(nvs_config::Cap::NetConnect),
    ),
    // `startTrace` and `startProfile` create the file they name, and each asks
    // its own capability for that path. Neither `fs.write` nor the other one
    // grants it. The rest of the class prints to the request's diagnostics or
    // reads counters the program already holds. `recordIfArmed` reads the
    // captures a developer armed, and only the server's own account arms one.
    (r"Core\Debug", "dump", None),
    (r"Core\Debug", "recordIfArmed", None),
    (r"Core\Debug", "render", None),
    (r"Core\Debug", "startCoverage", None),
    (r"Core\Debug", "stopCoverage", None),
    (r"Core\Debug", "coverage", None),
    (
        r"Core\Debug",
        "startTrace",
        Some(nvs_config::Cap::DebugTrace),
    ),
    (r"Core\Debug", "stopTrace", None),
    (
        r"Core\Debug",
        "startProfile",
        Some(nvs_config::Cap::DebugProfile),
    ),
    (r"Core\Debug", "stopProfile", None),
    // `saveTo` writes an uploaded part to the path it names, and removes what
    // it wrote when the part fails, through `Core\IO`'s own write. Every other
    // member reads the part from the request body.
    (r"Core\Request\Part", "name", None),
    (r"Core\Request\Part", "filename", None),
    (r"Core\Request\Part", "contentType", None),
    (r"Core\Request\Part", "content", None),
    (r"Core\Request\Part", "readAll", None),
    (
        r"Core\Request\Part",
        "saveTo",
        Some(nvs_config::Cap::FsWrite),
    ),
    (r"Core\Request\Part", "peek", None),
    // `saveTo` writes a response body to the path it names, as
    // `Core\Request\Part::saveTo` does. Every other member reads the response
    // on the connection `Core\Http\Client::openStream` opened under `net.connect`.
    (r"Core\Http\Stream", "status", None),
    (r"Core\Http\Stream", "header", None),
    (r"Core\Http\Stream", "headers", None),
    (r"Core\Http\Stream", "events", None),
    (r"Core\Http\Stream", "lines", None),
    (r"Core\Http\Stream", "chunks", None),
    (
        r"Core\Http\Stream",
        "saveTo",
        Some(nvs_config::Cap::FsWrite),
    ),
];

/// What an option of [`OPTION_CAPABILITIES`] may be with no capability.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FreeValue {
    /// Only leaving the option out, or writing `null`.
    Absent,
    /// This `bool`, written as a literal.
    Bool(bool),
    /// This case of this enum. The row is about an option of that enum's type
    /// alone, so an option of another type with the same name is not on it.
    Case(&'static str, &'static str),
}

/// Every option that makes a call need one more capability than its member's
/// rows of [`CAPABILITIES`], with the value that needs none.
///
/// The key is the option's name and not its member, because each of these
/// means the same at every member that has it, and a new member with one is
/// held to it from the day it exists. The checker adds the capability to a call
/// that writes the option with any other value than the free one, and with any
/// value that is not a literal, since it cannot know what that is
/// (`rule:security/authority-is-the-enclosing-namespace`). The door asks the
/// operator's grant for the host when the call runs.
///
/// `every_capability_is_asked_of_a_namespace_or_has_a_reason` fails on a
/// capability that is on no table.
///
/// **What it spends:** nothing at run time. Like [`CAPABILITIES`], only the
/// checker, the tests and `nvs meta` read it.
pub const OPTION_CAPABILITIES: &[(&str, FreeValue, nvs_config::Cap)] = &[
    (
        crate::http::CONNECT_TO_OPTION,
        FreeValue::Absent,
        nvs_config::Cap::NetConnectTo,
    ),
    (
        crate::http::REDIRECT_TO_HTTP_OPTION,
        FreeValue::Bool(false),
        nvs_config::Cap::NetDowngrade,
    ),
    (
        crate::http::TLS_CA_OPTION,
        FreeValue::Absent,
        nvs_config::Cap::TlsAnchors,
    ),
    (
        crate::http::TLS_PIN_OPTION,
        FreeValue::Absent,
        nvs_config::Cap::TlsPin,
    ),
    (
        crate::http::TLS_VERIFY_HOST_OPTION,
        FreeValue::Bool(true),
        nvs_config::Cap::TlsAnyName,
    ),
    (
        crate::http::TLS_VERIFY_OPTION,
        FreeValue::Bool(true),
        nvs_config::Cap::TlsInsecure,
    ),
    (
        "tls",
        FreeValue::Case(crate::ldap::TLS_NAME, "Required"),
        nvs_config::Cap::LdapCleartext,
    ),
];

/// Every class none of whose members reaches a door, each with the reason
/// (`rule:security/capability-declaration-is-one-table`).
///
/// [`CAPABILITIES`]' other half: each class in [`CLASSES`] is on exactly one
/// of the two, and `every_core_class_has_capability_rows_or_a_reason_for_none`
/// fails on a class on neither, on both, or here with an empty reason. A class
/// here needs no capability for any member, so [`crate::cap::needs`] returns
/// nothing for it. The reason is checked, not trusted:
/// `no_class_with_a_reason_for_none_calls_a_door` fails when a door call names
/// a member of a class here, or forwards one in a module whose every class is
/// here.
///
/// A class whose members differ is never here: each member gets its own row in
/// [`CAPABILITIES`], `None` where it reaches nothing. Many classes here work on
/// an object a member of a class in [`CAPABILITIES`] opened, such as a database
/// connection or an HTTP response. That member asked when it opened it, and
/// the reason says which one. A class that reaches something outside the
/// request that no capability names, such as the terminal or the clock, says
/// what it reaches.
///
/// **What it spends:** nothing at run time. Like [`CAPABILITIES`], only the
/// checker, the tests and `nvs meta` read it.
pub const NEEDS_NONE: &[(&str, &str)] = &[
    // Computation over the arguments and the request's own memory.
    (r"Core\Str", "computes over its arguments"),
    (r"Core\Arr", "computes over its arguments"),
    (
        r"Core\Attributes",
        "reads the attributes compiled into the program",
    ),
    (r"Core\Math", "computes over its arguments"),
    (r"Core\Decimal", "computes over its arguments"),
    (r"Core\BigInt", "computes over its arguments"),
    (
        r"Core\Regex",
        "computes over its arguments, with a compiled-pattern cache per core",
    ),
    (r"Core\Regex\Match", "reads a match the program holds"),
    (
        r"Core\Regex\Pattern",
        "computes over its arguments, as `Core\\Regex` does",
    ),
    (r"Core\Json", "computes over its arguments"),
    (
        r"Core\Json\Elements",
        "reads a source the program already opened or received",
    ),
    (
        r"Core\Json\Pieces",
        "reads a source the program already opened or received",
    ),
    (r"Core\Encoding", "computes over its arguments"),
    (r"Core\Bytes", "computes over its arguments"),
    (
        r"Core\Path",
        "computes over path text, and reads the working directory's name",
    ),
    (
        r"Core\IO\Lines",
        "reads the file `Core\\IO::lines` opened, as the loop goes",
    ),
    (
        r"Core\IO\StdinStream",
        "reads the process's standard input, which the operator connected",
    ),
    (
        r"Core\IO\Walk",
        "lists the folders below the one `Core\\IO::walk` opened as the loop goes, and each asks \
         `fs.read` again",
    ),
    (
        r"Core\IO\Entry",
        "reads one name `Core\\IO::walk` already listed",
    ),
    (
        r"Core\Process\Result",
        "reads the result of a finished `Core\\Process::run`",
    ),
    (
        r"Core\Process\Handle",
        "works on the child `Core\\Process::spawn` started under `process.exec`",
    ),
    (r"Core\Time", "reads the clock and the time zone database"),
    (
        r"Core\Time\Instant",
        "computes over its value, and reads the time zone database",
    ),
    (
        r"Core\Time\DateTime",
        "computes over its value, and reads the time zone database",
    ),
    (r"Core\Time\Date", "computes over its value"),
    (r"Core\Time\TimeOfDay", "computes over its value"),
    (r"Core\Time\Duration", "computes over its value"),
    (
        r"Core\Time\Zone",
        "reads the time zone database and the host's own zone",
    ),
    (r"Core\ObjectMap", "computes over its contents"),
    (r"Core\ObjectSet", "computes over its contents"),
    (r"Core\Heap", "computes over its contents"),
    (
        r"Core\Random",
        "reads the operating system's random number generator",
    ),
    (r"Core\Random\Seeded", "computes over its own seed"),
    (
        r"Core\Uuid",
        "reads the random number generator and the clock",
    ),
    (
        r"Core\Hash",
        "computes over its arguments, or reads a file the program already opened",
    ),
    (r"Core\Hash\Stream", "computes over what it is fed"),
    (r"Core\Uri", "computes over its arguments"),
    (
        r"Core\Router",
        "reads the program's routes and the configured origin, and runs the matched handler",
    ),
    (r"Core\Router\Match", "reads a match the program holds"),
    (r"Core\Csv", "computes over its arguments"),
    (
        r"Core\Csv\Rows",
        "reads a source the program already opened or received",
    ),
    (
        r"Core\Zip\Chunks",
        "reads a source the program already opened or received",
    ),
    (r"Core\Serialize", "computes over its arguments"),
    (r"Core\Validate", "computes over its arguments"),
    (r"Core\Out", "redirects the request's own output"),
    (
        r"Core\Test",
        "runs requests and the program's own entry inside the test process, against fakes it \
         holds, reads the test's own server address, and moves its own clock",
    ),
    (r"Core\Test\Response", "reads a response the test holds"),
    (
        r"Core\Test\RunResult",
        "reads the output of a run the test holds",
    ),
    (r"Core\Test\LogRecord", "reads a log line the test recorded"),
    (r"Core\Test\SentMail", "reads a mail the test kept unsent"),
    (r"Core\Test\PushedJob", "reads a job the test recorded"),
    (r"Core\Mail\Address", "computes over its arguments"),
    (
        r"Core\Mail\Preview",
        "reads a message `Core\\Mail::preview` built and did not send",
    ),
    (
        r"Core\Mail\Message",
        "reads a received message the program already holds",
    ),
    (
        r"Core\Mail\Report",
        "reads a received message's delivery report",
    ),
    (
        r"Core\Mail\ReportRecipient",
        "reads one recipient of a received delivery report",
    ),
    (
        r"Core\Imap\Mailbox",
        "works on the server or folder `Core\\Imap::open` opened, and a directory block's doors \
         ask `fs.read` again on each call",
    ),
    (
        r"Core\Imap\Folder",
        "works on the server or folder `Core\\Imap::open` opened, and a directory block's doors \
         ask `fs.read` or `fs.write` again on each call",
    ),
    (
        r"Core\FileTransfer\Connection",
        "works on the server or folder `Core\\FileTransfer::open` opened, and a directory \
         block's doors ask `fs.read` or `fs.write` again on each call",
    ),
    (
        r"Core\FileTransfer\Entry",
        "reads one entry a `Core\\FileTransfer\\Connection` listing already read",
    ),
    (
        r"Core\FileTransfer\Listing",
        "works on the connection `Core\\FileTransfer::open` opened",
    ),
    (
        r"Core\FileTransfer\Walk",
        "works on the connection `Core\\FileTransfer::open` opened",
    ),
    (
        r"Core\FileTransfer\Chunks",
        "works on the connection `Core\\FileTransfer::open` opened",
    ),
    (
        r"Core\Test\SentRequest",
        "reads a request the test recorded",
    ),
    (
        r"Core\Test\SentCommand",
        "reads a command the test recorded",
    ),
    (r"Core\Test\Outcome", "reads a test's result"),
    (r"Core\Test\Summary", "reads a test run's results"),
    (r"Core\Task", "runs the request's own tasks"),
    (
        r"Core\Task\Channel",
        "passes values between the request's own tasks",
    ),
    (
        r"Core\Script\Handle",
        "waits on a script that `spawn script` started",
    ),
    (
        r"Core\Script",
        "reads the running script's arguments and exit hooks",
    ),
    (
        r"Core\Script\ExitReport",
        "reads a finished script's report",
    ),
    (r"Core\Program", "reads the running program's identity"),
    (
        r"Core\Program\FoundClass",
        "reads one of the program's own classes, and builds an object of it",
    ),
    // The terminal, which the operator connected to the process.
    (
        r"Core\Cli",
        "writes to and reads from the terminal the operator connected, and reads the words the \
         program was started with",
    ),
    (
        r"Core\Cli\Text",
        "computes over its text, and reads the terminal's color depth",
    ),
    (r"Core\Cli\Color", "computes over its arguments"),
    (r"Core\Cli\Style", "computes over its arguments"),
    (
        r"Core\Cli\Live",
        "draws on the terminal the operator connected",
    ),
    (
        r"Core\Cli\Progress",
        "draws on the terminal the operator connected",
    ),
    (
        r"Core\Command",
        "reads the command line, and runs the program's own handler",
    ),
    // The request itself, and the server it arrived at.
    (
        r"Core\Server",
        "reads whether the server is draining, and the request's trace id",
    ),
    (r"Core\Signal", "stores the request's handler"),
    (r"Core\Budget", "reads the request's own counters"),
    (r"Core\Request", "reads the request and its body"),
    (r"Core\Request\Mount", "reads the request's mount"),
    (r"Core\Request\BodyStream", "reads the request body"),
    (
        r"Core\Request\Files",
        "reads the uploaded parts of the request body",
    ),
    (
        r"Core\Request\PartContent",
        "reads an uploaded part of the request body",
    ),
    (r"Core\Response\Stream", "writes the response body"),
    // The `shared` store still asks `cache.shared` at its door in `cache.rs`, which is the
    // operator's grant. No member gets that row: a package that reads the current user's session
    // reads request data, and the row would ask for it on the file store too.
    (
        r"Core\Session",
        "reads and writes the request's session, in the store `[session]` names",
    ),
    (r"Core\Socket\Message", "reads a message the program holds"),
    (
        r"Core\Topic",
        "passes messages between the server's own connections",
    ),
    (r"Core\Sse\Message", "reads a message the program holds"),
    (r"Core\Fatal", "stores the request's handler"),
    (r"Core\Taint", "returns its argument with another qualifier"),
    (
        r"Core\Secret",
        "returns its argument with another qualifier",
    ),
    // Cryptography, which reads the clock and the random number generator.
    (r"Core\Cldr", "reads locale data compiled into the binary"),
    (
        r"Core\Password",
        "computes a hash, with a salt from the random number generator",
    ),
    (
        r"Core\Crypto",
        "computes over its arguments, with the random number generator",
    ),
    (r"Core\Crypto\PublicKey", "computes over its key"),
    (
        r"Core\Crypto\KeyPair",
        "computes over its key, with the random number generator",
    ),
    (r"Core\SignedCookie", "computes over its arguments"),
    (
        r"Core\Csrf",
        "computes a token over the request's session, in the store `[session]` names",
    ),
    (r"Core\Totp", "computes over its arguments and the clock"),
    (
        r"Core\Passkey",
        "computes over its arguments and the request's session, in the store `[session]` names",
    ),
    (
        r"Core\Passkey\Credential",
        "reads a credential the program holds",
    ),
    (
        r"Core\WebPush\Subscription",
        "reads a subscription the program holds",
    ),
    (
        r"Core\WebPush\Sent",
        "reads the result of `Core\\WebPush::send`",
    ),
    (r"Core\Jwt", "computes over its arguments and the clock"),
    (r"Core\Jwt\KeySet", "computes over its keys"),
    (
        r"Core\Jwe",
        "computes over its arguments, with the random number generator",
    ),
    (r"Core\Jwe\Key", "computes over its key"),
    (
        r"Core\Signature",
        "computes over its arguments and the clock",
    ),
    // Documents, built and read in memory.
    (r"Core\Html", "computes over its arguments"),
    (r"Core\Html\Markup", "computes over its value"),
    (
        r"Core\Markdown",
        "computes over its arguments, or reads a source the program opened",
    ),
    (
        r"Core\Markdown\Groups",
        "reads a source the program already opened or received",
    ),
    (r"Core\Markdown\Live", "computes over what it is fed"),
    (r"Core\Markdown\Update", "reads an update the program holds"),
    (r"Core\Xml", "computes over its arguments"),
    (r"Core\Xml\Node", "computes over its value"),
    (
        r"Core\Xml\Reader",
        "reads a source the program already opened or received",
    ),
    (r"Core\Xml\Writer", "builds a document in memory"),
    (
        r"Core\Compress",
        "computes over its arguments, or reads a source the program opened",
    ),
    (r"Core\Compress\Compressor", "computes over what it is fed"),
    (
        r"Core\Compress\Decompressor",
        "computes over what it is fed",
    ),
    (
        r"Core\Mime",
        "computes over its arguments, or reads a source the program opened",
    ),
    // An HTTP response, on the connection `Core\Http\Client` opened under `net.connect`.
    (
        r"Core\Http\Target",
        "reads a target `Core\\Http::allowUrl` checked",
    ),
    (
        r"Core\Http\Identity",
        "reads a key and certificate from its arguments",
    ),
    (
        r"Core\Http\Response",
        "reads a response the client already received",
    ),
    (r"Core\Http\TlsInfo", "reads a connection's TLS details"),
    (
        r"Core\Http\Socket",
        "works on the socket `Core\\Http\\Client::openSocket` opened",
    ),
    (r"Core\Http\Event", "reads an event the program holds"),
    (
        r"Core\Http\Events",
        "reads the response `Core\\Http\\Client::openStream` opened",
    ),
    (
        r"Core\Http\Lines",
        "reads the response `Core\\Http\\Client::openStream` opened",
    ),
    (
        r"Core\Http\Chunks",
        "reads the response `Core\\Http\\Client::openStream` opened",
    ),
    // The process and the server's own state.
    (r"Core\Os", "reads facts about the process and the host"),
    (
        r"Core\Cache\Store",
        "works on the store `Core\\Cache::memory` or `Core\\Cache::shared` returned, and the shared \
         one asks `cache.shared` again on each call",
    ),
    (
        r"Core\Cache\SecretEntry",
        "reads an entry the program holds",
    ),
    (
        r"Core\RateLimit\Decision",
        "reads a decision the program holds",
    ),
    (r"Core\Metrics", "records into the server's own metrics"),
    // Reflection over the program's own classes.
    (r"Core\Reflect", "reads the program's own classes"),
    (
        r"Core\Reflect\ClassInfo",
        "reads and calls the program's own classes",
    ),
    (
        r"Core\Reflect\MethodInfo",
        "reads the program's own classes",
    ),
    (
        r"Core\Reflect\PropertyInfo",
        "reads the program's own classes",
    ),
    (
        r"Core\Reflect\ParameterInfo",
        "reads the program's own classes",
    ),
    (
        r"Core\Reflect\ConstantInfo",
        "reads the program's own classes",
    ),
    (
        r"Core\Reflect\AttributeInfo",
        "reads the program's own classes",
    ),
    (r"Core\Reflect\EnumInfo", "reads the program's own classes"),
    (r"Core\Ast", "parses its argument"),
    (r"Core\Ast\Node", "reads a node the program holds"),
    // A database, on the connection `Core\Db::open` or `Core\Db::connect` made.
    (
        r"Core\Db\Connection",
        "works on the connection `Core\\Db::open` or `Core\\Db::connect` made",
    ),
    (
        r"Core\Db\Transaction",
        "works on the connection `Core\\Db::open` or `Core\\Db::connect` made",
    ),
    (r"Core\Db\Rows", "reads rows the program holds"),
    (
        r"Core\Db\Stream",
        "works on the connection `Core\\Db::open` or `Core\\Db::connect` made",
    ),
    (r"Core\Db\Row", "reads a row the program holds"),
    (r"Core\Db\Write", "reads the result of a write"),
    (r"Core\Db\Column", "reads a column the program holds"),
    (r"Core\Db\InList", "computes over its arguments"),
    (r"Core\Db\Plan", "reads a plan the program holds"),
    (r"Core\Db\Plan\Step", "reads a step the program holds"),
    // A directory, on the connection `Core\Ldap::open` or `Core\Ldap::connect` made.
    (
        r"Core\Ldap\Connection",
        "works on the server `Core\\Ldap::open` or `Core\\Ldap::connect` reached",
    ),
    (
        r"Core\Ldap\Entries",
        "works on the server `Core\\Ldap::open` or `Core\\Ldap::connect` reached",
    ),
    (
        r"Core\Ldap\Changes",
        "works on the server `Core\\Ldap::open` or `Core\\Ldap::connect` reached",
    ),
    (r"Core\Ldap\Entry", "reads an entry the program holds"),
    (r"Core\Ldap\Filter", "computes over its arguments"),
    (r"Core\Ldap\Change", "computes over its arguments"),
    (r"Core\Ldap\Dn", "computes over its arguments"),
    (r"Core\Ldap\Sid", "computes over its arguments"),
    (r"Core\Ldap\Ad", "computes over its arguments"),
    (r"Core\Ldap\Ad\AccountFlags", "computes over its arguments"),
    (r"Core\Ldap\Ad\GroupType", "computes over its arguments"),
    (r"Core\Queue\Id", "computes over its arguments"),
    (
        r"Core\Queue\JobStatus",
        "reads a job's record `Core\\Queue::status` already returned",
    ),
    (
        r"Core\Queue\AttemptError",
        "reads a job's last error, part of a record the program already holds",
    ),
];

/// Every language construct that reaches a door, and the capability it needs:
/// [`CAPABILITIES`]' question for code that is not a `Core` member
/// (`rule:security/capability-declaration-is-one-table`).
///
/// `spawn script` runs another file, or a static method, as an isolate of its
/// own (`rule:security/script-spawn-capability`). The checker reads the row
/// through [`crate::cap::construct_needs`] and holds the construct to the
/// calling namespace's `[grants]` line, in the path form and the method form
/// alike. Its door is `nvs_runtime::script::resolve`, which asks the
/// operator's grant when the spawn runs. `nvs meta` renders this table beside
/// the other one.
pub const CONSTRUCT_CAPABILITIES: &[(&str, Option<nvs_config::Cap>)] =
    &[("spawn script", Some(nvs_config::Cap::ScriptSpawn))];

/// The members code in a package's namespace may call with no `fs.read` grant
/// when the path, its first argument, is a string literal naming a file of the
/// package's own set (`rule:packaging/a-package-carries-only-its-source-and-what-it-lists`).
///
/// Each one reads one named file or a fact about it, and needs `fs.read` alone
/// in [`CAPABILITIES`]. `list`, `walk` and `within` are not here, because they
/// read names the package did not list, and `copy` and `open` are not, because
/// they can write.
///
/// Each is on [`PREPARED_MEMBERS`] too: its argument 0 is the
/// `nvs_config::capability::own_file_word` of the file the compiler approved,
/// or `0`, and its door passes `fs.read` for that file alone, outside the
/// operator's scope. **What it spends:** one integer argument per call.
pub const OWN_FILE_READS: &[(&str, &str)] = &[
    (crate::io::NAME, "read"),
    (crate::io::NAME, "readText"),
    (crate::io::NAME, "readBytes"),
    (crate::io::NAME, "lines"),
    (crate::io::NAME, "exists"),
    (crate::io::NAME, "isFile"),
    (crate::io::NAME, "isReadable"),
    (crate::io::NAME, "size"),
    (crate::io::NAME, "metadata"),
    (crate::io::NAME, "modifiedAt"),
];

/// `rule:expressions/nullable-conversion`
/// The `Core` classes that declare a `tryParse` beside their `parse` —
/// `rule:expressions/try-parse`'s
/// closed exception to `rule:core-api/shape-rules`
/// R5's `try…` ban.
///
/// A **list, not a roster**: unlike [`CONSTRUCTORS`] this drives nothing at
/// run time, because `tryParse` is an ordinary member with an ordinary symbol
/// that an ordinary `Core\Uri::tryParse($s)` call site resolves. It exists so
/// `a_try_parse_is_its_own_class_parse_made_nullable` can hold `rule:expressions/try-parse`'s three
/// conditions mechanically, and so a class added here has to be added
/// deliberately rather than by writing a member with a suggestive name.
///
/// This replaces the withdrawn `PARSE_ROSTER`, which carried one **non**-member
/// symbol per class for `$s as ?Core\Uri` to lower to. `rule:expressions/nullable-conversion-availability` withdrew
/// that form: `as` never targets a class now, with no exceptions, so nothing
/// here is chained into [`crate::symbols`] and `nvs-ir` has no roster to read.
pub const TRY_PARSE_CLASSES: &[&str] = &[crate::uri::NAME, crate::uuid::NAME];

/// Every `Core` class a program may write `new` on, with the constructor that
/// builds one — the `Core\ObjectMap`/`ObjectSet`/`Heap` collections and
/// `Core\Random`'s seeded generator.
///
/// A roster rather than a synthetic `constructor` row on [`CoreClass`], for
/// the reason [`crate::instance`]'s module docs give: a `Core` class has no
/// member a program resolves here, and `nvs-ir` reads this to lower `new` on
/// one to an ordinary helper call. A name here **must** be in [`CLASSES`] —
/// unlike [`GENERIC_CLASSES`], whose arity is a property of that roster
/// rather than of anything registered — because the helper builds an instance
/// against that class's declared [`CoreClass::slots`].
///
/// The second half is a whole [`CoreMethod`] rather than a bare symbol so that
/// **a constructor can take arguments**: `Core\Heap` is ordered by a
/// comparator given at construction, and one written `params`/`defaults` pair
/// is what lets `nvs_types::core_lib` seed it as an ordinary `constructor`
/// signature — the same shape every other `Core` row is checked through,
/// rather than a second arity rule reachable only from `new`. Its `name` is
/// `constructor` and its `return_ty` the class itself, so it reads the same
/// way in a signature table as a user-declared one.
pub const CONSTRUCTORS: &[(&str, &CoreMethod)] = &[
    (crate::objmap::NAME, &crate::objmap::NEW),
    (crate::objset::NAME, &crate::objset::NEW),
    (crate::heap::NAME, &crate::heap::NEW),
    (crate::channel::NAME, &crate::channel::NEW),
    (crate::random::SEEDED_NAME, &crate::random::SEEDED_NEW),
];

/// The constructor that builds a `class` instance, or `None` when `new` on it
/// is not a thing a program may write — which is every other name.
#[must_use]
pub fn constructor_of(class: &str) -> Option<&'static CoreMethod> {
    nvs_footprint::class(class);
    CONSTRUCTORS
        .iter()
        .find(|(name, _)| *name == class)
        .map(|(_, method)| *method)
}

/// How a `Core\ObjectMap` or `Core\ObjectSet` keys its store, which the
/// checker picks from its first type argument. [`crate::identity_store`] is
/// its home.
pub use crate::identity_store::Keying;

/// The constructors of a collection keyed other than by the chain, as
/// `(class, keying, symbol)`. Each builds the same class as its
/// [`CONSTRUCTORS`] row and takes the same arguments: none.
pub const KEYED_CONSTRUCTORS: &[(&str, Keying, &str)] = &[
    (
        crate::objmap::NAME,
        Keying::Str,
        crate::objmap::NEW_STRING_SYMBOL,
    ),
    (
        crate::objmap::NAME,
        Keying::Int,
        crate::objmap::NEW_INT_SYMBOL,
    ),
    (
        crate::objset::NAME,
        Keying::Str,
        crate::objset::NEW_STRING_SYMBOL,
    ),
    (
        crate::objset::NAME,
        Keying::Int,
        crate::objset::NEW_INT_SYMBOL,
    ),
    (
        crate::objmap::NAME,
        Keying::Object,
        crate::objmap::NEW_OBJECT_SYMBOL,
    ),
    (
        crate::objset::NAME,
        Keying::Object,
        crate::objset::NEW_OBJECT_SYMBOL,
    ),
];

/// The symbol that builds a `class` instance keyed by `keying`, or `None`
/// when `new` on it is not a thing a program may write — which is every other
/// name.
///
/// A class with no [`KEYED_CONSTRUCTORS`] row for `keying` is built by its
/// [`CONSTRUCTORS`] row, which is the chain's for the two collections.
#[must_use]
pub fn constructor_symbol(class: &str, keying: Keying) -> Option<&'static str> {
    KEYED_CONSTRUCTORS
        .iter()
        .find(|(name, keyed, _)| *name == class && *keyed == keying)
        .map(|(_, _, symbol)| *symbol)
        .or_else(|| constructor_of(class).map(|method| method.symbol))
}

/// The `Core\Class::member` the member at linker symbol `symbol` is written as,
/// for its own symbol and for its owning entry's `<symbol>_owned`, or `None`
/// for a symbol no row of [`CLASSES`] or [`CONSTRUCTORS`] names: a
/// construct such as `spawn script`, or a helper the compiler calls on its own.
///
/// What `rule:testing/debug-probes`'s call probes report a `Core` call as, so a
/// trace and a profile name the member the program wrote. The table is built
/// once per process at the first lookup, and holds one string per member.
#[must_use]
pub fn member_label(symbol: &str) -> Option<&'static str> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static LABELS: OnceLock<HashMap<&'static str, String>> = OnceLock::new();
    LABELS
        .get_or_init(|| {
            CLASSES
                .iter()
                .flat_map(|class| class.members().map(move |method| (class.name, method)))
                .chain(CONSTRUCTORS.iter().map(|(class, method)| (*class, *method)))
                .flat_map(|(class, method)| {
                    let label = format!("{class}::{}", method.name);
                    // A member's owning entry is the same member, so a call
                    // the compiler moved its subject into has the same label.
                    let owned = crate::owning_entry(method.symbol)
                        .map(|owned| (owned.symbol, label.clone()));
                    std::iter::once((method.symbol, label)).chain(owned)
                })
                // A keyed constructor is the class's constructor.
                .chain(
                    KEYED_CONSTRUCTORS
                        .iter()
                        .map(|(class, _, symbol)| (*symbol, format!("{class}::constructor"))),
                )
                .collect()
        })
        .get(symbol)
        .map(String::as_str)
}

/// One `Core`-owned enum — `rule:enums/closed-integer-type`'s
/// closed, named integer type, declared here rather than in Novis source.
#[derive(Clone, Copy, Debug)]
pub struct CoreEnum {
    /// The fully-qualified name exactly as written in source: `Core\Audience`
    /// for an enum its namespace declares, and `Core\Arr::Order` for one a
    /// class owns (`rule:enums/an-enum-lives-in-the-class-that-uses-it`). The
    /// owned spelling is the key `nvs_hir::QName::member` builds, so the
    /// checker seeds both kinds through one `QName::parse`.
    pub name: &'static str,
    /// Its cases, in declaration order. The value is each case's own
    /// constant, written out rather than auto-incremented: `rule:enums/declaration`'s
    /// auto-increment is a *source* convenience, and a table read by the
    /// compiler has nothing to gain from re-deriving what it could state.
    pub cases: &'static [(&'static str, i64)],
    /// Its reference card, or `None` for an enum nobody has documented yet —
    /// the same seam [`CoreMethod::doc`] is, on the roster it left out.
    pub doc: Option<&'static EnumDoc>,
}

impl CoreEnum {
    /// The class whose body declares this enum, `Core\Arr` for
    /// `Core\Arr::Order`, or `None` for an enum its namespace declares.
    #[must_use]
    pub fn owner(&self) -> Option<&'static str> {
        self.name.split_once("::").map(|(owner, _)| owner)
    }

    /// The name a program writes after its owner or namespace: `Order` for
    /// `Core\Arr::Order`, and `RoundMode` for `Core\RoundMode`.
    #[must_use]
    pub fn short_name(&self) -> &'static str {
        let tail = self.name.rsplit('\\').next().unwrap_or(self.name);
        tail.split_once("::").map_or(tail, |(_, name)| name)
    }
}

/// One enum's reference documentation — `rule:core-api/reference-card`'s card for the values a
/// parameter may take, so a `{ mode: RoundMode::HalfEven }` is explained where
/// `RoundMode` is declared and not only where `round` is.
///
/// The same rules as [`MethodDoc`]: inline markdown, one or two sentences a
/// field, **an empty string or an empty slice means "not written yet"**, and
/// `nvs meta --json` omits such a field. Spends the same kind of memory as
/// [`MethodDoc`]: static strings, per process.
#[derive(Clone, Copy, Debug)]
pub struct EnumDoc {
    /// What the enum chooses between, in one or two sentences.
    pub short: &'static str,
    /// One entry per case, in [`CoreEnum::cases`]' declaration order and
    /// matched to a case **by name** — `every_enum_case_doc_names_a_real_case`
    /// holds the two rosters together. Empty for an enum whose cases are a
    /// table rather than a card, such as one case per WHATWG encoding.
    pub cases: &'static [CaseDoc],
}

/// One enum case's name and description.
#[derive(Clone, Copy, Debug)]
pub struct CaseDoc {
    /// The case's name exactly as [`CoreEnum::cases`] spells it — `Asc`,
    /// `HalfEven`.
    pub name: &'static str,
    /// What choosing this case means, in one sentence.
    pub desc: &'static str,
}

/// Every enum `Core` owns.
///
/// A second roster beside [`CLASSES`] rather than a member of it, because an
/// enum is not a class: `rule:classes/no-free-functions-or-constants`
/// puts every *callable* on a class, and an enum has none. `nvs_types::enums`
/// seeds its own table from this, so `Core\Arr::Order::Desc` resolves to an integer
/// constant through exactly the machinery a user-declared `enum` already goes
/// through — the same "seed a table rather than special-case `Core`" rule
/// `nvs_types::core_lib` states for members.
///
/// A `Core\Time` `Month { January … December }` enum is deliberately
/// absent: no member takes or answers with it yet, and an entry here is
/// reachable from source the moment it exists — a case a program can write and
/// pass nowhere is surface with no meaning behind it. That is the test every
/// row below has passed, and it is the one [`crate::router::METHOD`] passes
/// through an *attribute* rather than through a member: `rule:routing/route-attribute`'s
/// `#[Route(method: …)]` is where a program writes a case of it, and
/// [`crate::router::AUDIENCE`] passes it the same way, through `rule:attributes/access-payload`'s `#[Access(allow: …)]`.
///
/// One line per enum, declared beside the member that takes it — the same
/// rule [`CLASSES`] follows, for the same reason.
pub const ENUMS: &[CoreEnum] = &[
    crate::arr::ORDER,
    crate::arr::SET_ON,
    crate::str::NORMAL_FORM,
    crate::math::ROUND_MODE,
    crate::encoding::CHARSET,
    crate::time::UNIT,
    crate::time::WEEKDAY,
    crate::hash::DIGEST,
    // Beside `Core\Hash::Digest` because it is the same decision on a second
    // subsystem: a format chosen at the call site is a closed enum, never a
    // name in a string that a run-time comparison has to validate.
    crate::compress::CODEC,
    // The cipher a `Core\Crypto::seal` or `::open` names, beside `Core\Hash::Digest`
    // and `Core\Compress\Codec` because it is their decision a third time: the
    // primitive is a closed case at the call site, never the mode string
    // `openssl_encrypt` reads, and this one carries no default either.
    crate::crypto::CIPHER,
    // Beside the cipher because it is the same class's other closed choice, on
    // the asymmetric half: which key a program means, named at the call rather
    // than sniffed out of the encoding. It is also where RSA's two signature
    // schemes are told apart, which a PKCS#8 or SPKI key cannot do for itself.
    crate::crypto::KEY_KIND,
    // And the encoding that key crosses in, which is the third closed choice of
    // the same class: `exportKey`'s own three formats, named at the call rather
    // than sniffed out of the octets a program was handed.
    crate::crypto::KEY_FORMAT,
    // A passkey's signature algorithm, after the key kinds because it is the same choice made by
    // an authenticator: ES256 or Ed25519, and no third.
    crate::passkey::ALGORITHM,
    // The answer `Core\Mime::detect` gives, whose zero case is `Unknown`: a
    // detection that cannot say is an ordinary case rather than an error, and
    // a closed one so a caller never compares against a media-type spelling
    // that occurs nowhere.
    crate::mime::TYPE,
    // What `Core\Xml\Node::kind` answers with, and the one roster both parsers
    // build against — closed at five, so a walk over a document is exhaustive.
    // Beside `Core\Mime`'s because both are document formats, and for the
    // reason the format classes sit together in [`CLASSES`].
    crate::xml::KIND,
    crate::log::LEVEL,
    crate::env::MODE,
    crate::env::CONTEXT,
    crate::env::PLATFORM,
    // What `Core\Router\Gate::refused` is told, ahead of the router's other two
    // because `Core\Router::dispatch` is the member that passes it.
    crate::router::REFUSAL,
    crate::router::METHOD,
    crate::router::AUDIENCE,
    // The two an `#[Api\Scheme]` writes, beside the router's because they too
    // pass through an attribute and through no member.
    crate::router::SCHEME_TYPE,
    crate::router::KEY_IN,
    // The one enum whose case values are not numbered from zero: they are the
    // HTTP status codes themselves, which [`crate::response::REDIRECT`]'s own
    // doc owns. It sits beside the router's two because all three are read off
    // one request.
    crate::response::REDIRECT,
    // The other half of the same response: `Set-Cookie`'s attribute, whose
    // three cases *are* numbered from zero because the wire never numbered
    // them — [`crate::response::SAME_SITE`] owns that contrast with the row
    // above it.
    crate::response::SAME_SITE,
    crate::cli::STREAM,
    crate::cli::COLOR_DEPTH,
    crate::cli::SHELL,
    crate::reflect::TYPE_KIND,
    crate::io::FILE_MODE,
    crate::cldr::PLURAL_CATEGORY,
    crate::script::EXIT_REASON,
    crate::db::DRIVER,
    crate::db::ISOLATION,
    crate::db::COLUMN_TYPE,
    crate::db::ERROR_KIND,
    // `rule:core-classes/schema-plan`'s grade, beside the database enums because it is read off a
    // plan the way `ErrorKind` above is read off a failure.
    crate::db::GRADE,
    crate::ldap::ERROR_KIND,
    crate::ldap::TLS,
    // What a received message is, and what a delivery report says for each recipient.
    crate::mail::receive::classify::KIND,
    crate::mail::receive::classify::ACTION,
    // `rule:core-classes/mail-send-error`'s kind, beside the other mail enums.
    crate::mail::SEND_ERROR_KIND,
    crate::ldap::SCOPE,
    crate::ldap::ACCOUNT_TYPE,
    // `rule:concurrency/claiming-is-one-statement` and `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s job lifecycle, immediately after the database enums
    // for the reason [`crate::queue::CLASS`] sits after the database classes: a
    // job is a row, and this enum is one of that row's columns as well as what
    // `Core\Queue::status` answers. [`crate::queue`]'s own docs own why there
    // are four cases and no `Failed`.
    crate::queue::STATE,
];

/// Looks a class up by its fully-qualified name.
#[must_use]
pub fn class(name: &str) -> Option<&'static CoreClass> {
    nvs_footprint::class(name);
    CLASSES.iter().find(|class| class.name == name)
}

/// Records, when `NVS_FOOTPRINT_LOG` names a log, that a program used the signatures of the class
/// `name`: the class itself, and every `Core` class and enum a parameter or return type of one of
/// its members names. A program that calls `Core\Process::run` is typed against
/// `Core\Process\Result` without ever looking that class up, so an edit to its row has to reach
/// the program too. The name is compared without regard to ASCII case, as the compiler compares
/// one.
pub fn record_signature(name: &str) {
    if !nvs_footprint::enabled() {
        return;
    }
    nvs_footprint::class(name);
    for named in signature_classes(name) {
        nvs_footprint::class(named);
    }
}

/// Every `Core` class and enum a parameter or return type of a member of the class `name` names,
/// sorted and without the class itself.
#[must_use]
pub fn signature_classes(name: &str) -> Vec<&'static str> {
    fn walk(ty: &CoreTy, into: &mut Vec<&'static str>) {
        match ty {
            CoreTy::Instance(name) | CoreTy::Enum(name) | CoreTy::EnumCase(name, _) => {
                into.push(name);
            }
            CoreTy::InstanceAt(name, args) => {
                into.push(name);
                args.iter().for_each(|arg| walk(arg, into));
            }
            CoreTy::Array(inner) | CoreTy::Nullable(inner) | CoreTy::Iterated(inner) => {
                walk(inner, into);
            }
            CoreTy::Union(members) => members.iter().for_each(|member| walk(member, into)),
            CoreTy::CallableSig(params, ret) => {
                params.iter().for_each(|param| walk(param, into));
                walk(ret, into);
            }
            _ => {}
        }
    }
    let Some(class) = CLASSES
        .iter()
        .find(|class| class.name.eq_ignore_ascii_case(name))
    else {
        return Vec::new();
    };
    let mut named = Vec::new();
    for member in class.members() {
        member
            .params
            .iter()
            .for_each(|param| walk(param, &mut named));
        walk(&member.return_ty, &mut named);
    }
    named.sort_unstable();
    named.dedup();
    named.retain(|found| *found != class.name);
    named
}

/// The `Core` interfaces `rule:core-classes/derive-attribute`'s attributes
/// stand for. A class carrying `#[Json\Derive]` implements the first of them
/// whether or not it writes the clause, and writing the clause is redundant
/// but accepted — so both names are ones a link clause may resolve to, while
/// neither is a [`CoreClass`] row, since a program calls no member on them.
pub const DERIVE_INTERFACES: &[&str] = &[r"Core\Json\Codec", r"Core\Db\Codec"];

/// Every `Core` name an `extends`/`implements` clause resolves: the classes
/// above, [`DERIVE_INTERFACES`] and [`CONTRACTS`]. A clause may name only the
/// last two, because every class is also in [`sealed_classes`], and the link
/// pass refuses those first.
///
/// This is what a front end hands `nvs_hir::CoreRoster::Names`, which is the
/// only authority on the question — `Core` is compiler-owned, so no source
/// file declares a name there and no symbol table can answer for one. **A
/// `Core` interface a program's class implements is a [`CoreContract`]** when
/// it has members a `Core` member calls, and joins [`DERIVE_INTERFACES`] when
/// an attribute stands for it. This function reads the tables and holds
/// nothing of its own.
#[must_use]
pub fn link_targets() -> Vec<&'static str> {
    CLASSES
        .iter()
        .map(|class| class.name)
        .chain(DERIVE_INTERFACES.iter().copied())
        .chain(CONTRACTS.iter().map(|contract| contract.name))
        .collect()
}

/// Every `Core` class, which no `extends` or `implements` clause may name
/// (`rule:core-api/core-classes-are-sealed`).
///
/// A front end hands it to `nvs_hir::CoreRoster::Names` as `sealed`. The names
/// stay in [`link_targets`] too, so a fix for an undeclared `Request` can
/// still offer `use Core\Request;`. A [`CoreInterface`], a
/// [`DERIVE_INTERFACES`] entry and a [`CoreContract`] are not classes and are
/// not here: the first is refused as closed, and the other two are what a
/// program's class implements.
#[must_use]
pub fn sealed_classes() -> Vec<&'static str> {
    CLASSES.iter().map(|class| class.name).collect()
}

/// Every `Core` type a program may name where a class, an interface or an
/// enum goes: the classes, every interface and the enums.
///
/// This is what a front end hands `nvs_hir::undeclared_name` as the roster a
/// fix may import from: a bare `Request` that resolved to nothing is offered
/// `use Core\Request;` because this list holds it. It is [`link_targets`]
/// widened by the enums, which no clause may name and any expression may.
#[must_use]
pub fn type_names() -> Vec<&'static str> {
    nvs_footprint::every_class();
    link_targets()
        .into_iter()
        .chain(INTERFACES.iter().map(|core| core.name))
        .chain(ENUMS.iter().map(|core| core.name))
        .collect()
}

/// A `Core` interface a program writes as a type, and only as a type: its
/// implementors are a closed list of `Core` classes, and none of them is a
/// program's.
///
/// **It owns no rows.** Its members are [`Self::rows`]' instance members minus
/// [`Self::beyond`], and every implementor carries each of them under the same
/// symbol, so a call on the interface is the same helper call a call on either
/// class is: no dispatch, no table, and nothing per value.
/// `crate::db::transaction`'s delegation sweep is what holds the implementors
/// to one roster. **No class may name one in an `implements` clause**, which is
/// why [`link_targets`] leaves the roster out: a program's own class would
/// reach those helpers with a receiver that has none of their slots.
///
/// A value is never an instance of the interface itself, so it has no
/// descriptor. `$v is Core\Db\Queryable` is the test against each of
/// [`Self::implementors`] in turn.
#[derive(Clone, Copy, Debug)]
pub struct CoreInterface {
    /// The fully-qualified name, as source writes it.
    pub name: &'static str,
    /// Every `Core` class that implements it. Each one carries all of
    /// [`Self::members`] under the same symbols.
    pub implementors: &'static [&'static str],
    /// The class whose instance rows the members are read from.
    rows: &'static CoreClass,
    /// The names among [`Self::rows`]' instance members that are that class's
    /// alone.
    beyond: &'static [&'static str],
}

impl CoreInterface {
    /// Builds the row: `rows` minus `beyond` are the members.
    pub(crate) const fn new(
        name: &'static str,
        implementors: &'static [&'static str],
        rows: &'static CoreClass,
        beyond: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            implementors,
            rows,
            beyond,
        }
    }

    /// Its members, each an instance member with the symbol every implementor
    /// declares it under.
    pub fn members(&self) -> impl Iterator<Item = &'static CoreMethod> + '_ {
        self.rows
            .instance
            .iter()
            .filter(|row| !self.beyond.contains(&row.name))
    }
}

/// Every [`CoreInterface`].
pub const INTERFACES: &[CoreInterface] = &[crate::db::QUERYABLE];

/// The name of every [`CoreInterface`]. A front end hands it to
/// `nvs_hir::CoreRoster::Names` as `closed`, so a program class that names one
/// in `implements` is told the interface exists and is closed to it.
#[must_use]
pub fn closed_interfaces() -> Vec<&'static str> {
    INTERFACES.iter().map(|core| core.name).collect()
}

/// Looks a [`CoreInterface`] up by its fully-qualified name.
#[must_use]
pub fn interface(name: &str) -> Option<&'static CoreInterface> {
    INTERFACES.iter().find(|interface| interface.name == name)
}

/// A `Core` interface a **program's** class implements, so that a `Core`
/// member can call back into it: [`CoreInterface`]'s opposite, whose
/// implementors are a closed list of `Core` classes.
///
/// **Its members are signatures and nothing else.** No member has a symbol,
/// because no `Core` code implements one: `nvs_types::core_lib` seeds each as
/// a bodiless instance member, which is what makes
/// `nvs_types::conformance` require all of them of an implementing class and
/// what makes a call on a value of the interface dispatch on that value's own
/// class. A native member reaches one through `nvs_runtime::call_method`, by
/// the name written here.
///
/// It is a roster of its own rather than an entry in `nvs_hir::interfaces`'
/// global one, because the name is under `Core` and a `Core` name is resolved
/// against the roster [`link_targets`] builds. [`link_targets`] holds every
/// entry, so `class Shop implements Core\Router\Gate` resolves, and
/// `nvs_types`' lowering of any `Core` name in a type position makes a
/// parameter typed by one accept every implementing class.
///
/// `$v is Core\Router\Gate` is not answered by this roster: the test folds as
/// it does for any `Core` name with no descriptor, and nothing needs it yet.
#[derive(Clone, Copy, Debug)]
pub struct CoreContract {
    /// The fully-qualified name, as source writes it.
    pub name: &'static str,
    /// The interface's reference card — `rule:core-api/reference-card`.
    pub doc: Option<&'static ClassDoc>,
    /// The name of each contract this one extends, as source writes it.
    /// `nvs_types::core_lib` seeds the edge to each, so a value of this
    /// contract is accepted where a parent is, and seeds each parent's members
    /// onto this one, so an implementing class owes them too.
    pub parents: &'static [&'static str],
    /// The members this contract declares itself. An implementing class must
    /// declare these and every member of each of [`Self::parents`].
    pub members: &'static [ContractMethod],
}

/// One member of a [`CoreContract`]: an instance method with no default, as
/// the interface declaration writes it.
#[derive(Clone, Copy, Debug)]
pub struct ContractMethod {
    /// The member's own name.
    pub name: &'static str,
    /// The `$name` of each parameter, one per entry of [`Self::params`].
    pub names: &'static [&'static str],
    /// Each parameter's declared type.
    pub params: &'static [CoreTy],
    /// The declared return type.
    pub return_ty: CoreTy,
    /// The member's reference card — `rule:core-api/reference-card`. `ret`
    /// says what the `Core` member that calls it does with the result.
    pub doc: Option<&'static MethodDoc>,
}

/// Every [`CoreContract`].
pub const CONTRACTS: &[CoreContract] = &[crate::router::GATE, crate::router::RESPONDER];

/// Looks a [`CoreContract`] up by its fully-qualified name.
#[must_use]
pub fn contract(name: &str) -> Option<&'static CoreContract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

/// Whether a `Core`-owned class renders as text —
/// `rule:classes/stringable`'s question, asked here because a `Core` class has no other place to
/// answer it: it declares no interfaces, so there is no `Stringable` for
/// `nvs_types` to prove against, and its members are the rows above rather
/// than entries in a class graph.
///
/// **Two rows answer yes, and they are two different rules.** A class the registry
/// gives a `toString` renders through that member, which is `rule:classes/stringable`
/// exactly. A **sink carrier** renders through
/// `rule:security/capture-answers-the-carrier`
/// instead and has no such member: it is the sink's own value type, holding
/// bytes that have *already* been through the sink, so `nvs_runtime` renders
/// it as precisely those bytes and asks for no member at all. That roster is
/// `nvs_runtime::is_carrier`'s and stays there — this reads it rather than
/// copying it, so the two cannot disagree about `Core\Cli\Text`.
///
/// A name this registry does not know is not a `Core` class at all, and
/// answers `false` — the caller's own diagnostic is the right answer for it
/// too, since nothing here will resolve a member on it either.
#[must_use]
pub fn class_renders(name: &str) -> bool {
    nvs_footprint::class(name);
    nvs_runtime::is_carrier(name) || render_symbol(name).is_some()
}

/// The symbol of `name`'s `toString` — the member half of [`class_renders`],
/// and `None` for both sink carriers, which have no member to name.
///
/// Factored out rather than searched twice: `crate::instance` puts this
/// address on the class's own descriptor, so a `Core` object reached through
/// an erased operand (`mixed $m = Core\Uri::parse(…); echo $m;`) renders
/// through the very implementation this check told the *checker* it would. A
/// second search here would be free to see a member that one did not.
#[must_use]
pub(crate) fn render_symbol(name: &str) -> Option<&'static str> {
    class(name).and_then(render_member)
}

/// [`render_symbol`] for a class already in hand, so a walk over the roster
/// does not search it again for each class.
#[must_use]
pub(crate) fn render_member(class: &CoreClass) -> Option<&'static str> {
    class
        .members()
        .find(|member| member.name == "toString")
        .map(|member| member.symbol)
}

/// The closed roster of members whose helper is handed the **class written at
/// the call site**, as an extra leading argument.
///
/// [`CoreTy::Written`] tells the *checker* what a `<...>` list binds; it says
/// nothing to the runtime, because a type argument is erased like every other
/// one (`rule:types/declaration`). A
/// member like `Core\Json::decodeAs<User>` needs more than the erasure: it has
/// to build a `User`, which means reaching that class's
/// `nvs_runtime::ClassDesc` from native Rust. `rule:testing/doubles`'s `double`
/// reaches the same descriptor for the opposite reason: what it builds is a
/// class that **conforms to** the one written, so the descriptor arrives as a
/// parent rather than as a layout to fill.
///
/// A roster rather than a field on [`CoreMethod`] because it names a handful of
/// members against two hundred member rows, and a field would be `false` on
/// nearly every one of them. `nvs-ir` reads this to decide whether to emit the block
/// of constants ahead of the call's own arguments; the helper's `args: [N]`
/// therefore counts **three** more than [`CoreMethod::params`] does.
///
/// **The descriptor is always argument 0, and on an instance member the
/// receiver moves to argument 3.** The block goes ahead of *everything*,
/// receiver included, rather than after it: what a call site wrote as its type
/// argument is a constant of the call and not a value of the receiver, and
/// putting it first means one rule for both kinds of member instead of two
/// positions to remember. So `Core\Db\Connection::queryAs<T>(string, array)` is
/// `args: [6]` — descriptor, list flag, wire contract, receiver, `$sql`,
/// `$params`. `nvs_ir::lower::Lowering::written_type_constants` is the one
/// place all three call paths emit it.
///
/// **Argument 1 is a `bool`: whether the class was written inside an
/// `array<...>`.** `decodeAs<array<User>>` hands over `User`'s descriptor and
/// `true`, because a list decode is the same decode run once per element and
/// there is no descriptor for `array` to send instead. It rides beside the
/// descriptor rather than being recovered from the document's own shape: the
/// checker has already given the call site the type `array<User>` or `User`,
/// and a helper guessing from the JSON would hand back the other one.
///
/// **Argument 2 is the wire contract of an inline shape**, where the type
/// argument named one instead of a class — `nvs_runtime::ShapeCodec`, and the
/// zero word where it named a class, whose own contract is on the descriptor in
/// argument 0. The slot is there either way, so a member reads one ABI rather
/// than branching on what its call site wrote; `nvs-ir`'s module docs, *A
/// shape's wire contract*, own why a shape's cannot ride on its descriptor.
///
/// **Each of `Core\Db\Queryable`'s written members is on it twice**, because
/// `rule:classes/no-traits`'s delegation is two registry rows and this roster is
/// keyed by the *declaring* class — the one `nvs_types::expr::calls` resolves a
/// call to. A member forwarded from `Core\Db\Transaction` to its connection is
/// still written on the transaction, so both spellings have to be here or the
/// same call through a `$tx` would lose its class.
pub const WRITTEN_CLASS_MEMBERS: &[(&str, &str)] = &[
    (r"Core\Arr", "shapeAs"),
    (r"Core\Json", "decodeAs"),
    (r"Core\Json", "decodeEach"),
    (r"Core\Jwt", "verifyIssued"),
    (r"Core\Request", "jsonAs"),
    (r"Core\Request", "queryParametersAs"),
    (r"Core\Request", "formFieldsAs"),
    (r"Core\Http\Response", "jsonAs"),
    (r"Core\Test\Response", "jsonAs"),
    (r"Core\Db\Connection", "queryAs"),
    (r"Core\Db\Transaction", "queryAs"),
    (r"Core\Db\Connection", "queryEachAs"),
    (r"Core\Db\Transaction", "queryEachAs"),
    (r"Core\Test", "double"),
    (r"Core\Test", "partial"),
];

/// Which positional parameter of `class::method` is `rule:security/isolate-shares-nothing`'s isolate entry,
/// if any is — the slot `nvs_types::expr::isolate`'s `check_entry` applies its
/// rule at.
///
/// Read off the row's own [`CoreTy::Entry`] rather than from a roster the
/// checker holds, and that is the whole reason the mark is on the type instead
/// of being a `(class, member)` pair like [`WRITTEN_CLASS_MEMBERS`]: a member
/// that opens an isolate gets the rule in the edit that writes its signature,
/// so `Core\Sse`'s row cannot land accepting a `callable` that rule refuses
/// because a second table was not updated. There is no roster to forget.
///
/// `None` for a member with no entry parameter, which is every member but the
/// two `rule:concurrency/an-upgrade-is-spawn-shaped` and
/// `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection` name.
#[must_use]
pub fn entry_parameter(class: &str, method: &str) -> Option<usize> {
    self::class(class)?
        .members()
        .find(|member| member.name == method)?
        .positional()
        .iter()
        .position(|param| matches!(param, CoreTy::Entry))
}

/// Whether `class::method` is one of [`WRITTEN_CLASS_MEMBERS`].
#[must_use]
pub fn takes_written_class(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    WRITTEN_CLASS_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose type argument must name an **enum**, and
/// whose helper is handed that enum's name as an extra leading argument.
///
/// An enum case is its backing integer at run time
/// (`rule:enums/representation`), so a native member that answers a case of
/// the enum its call site wrote cannot tell which enum that is from anything
/// it is handed: the type argument is erased by the time it runs, and an enum
/// has no descriptor [`WRITTEN_CLASS_MEMBERS`]' block could carry. The name is
/// what the helper looks the cases up by, through
/// `nvs_runtime::ClassTable::enum_desc`.
///
/// **The name is always argument 0**, ahead of the receiver, for
/// [`WRITTEN_CLASS_MEMBERS`]' reason: it is a constant of the call and not a
/// value of the receiver. It is a `string` the lowering builds fresh for the
/// call, so `args: [N]` counts **one** more than [`CoreMethod::params`] does,
/// receiver included. No member is on both rosters.
///
/// `nvs_types::expr::args::written_enum_of` refuses a type argument that is
/// not an enum with `E0841`, so the name the helper is handed always resolves.
pub const WRITTEN_ENUM_MEMBERS: &[(&str, &str)] = &[(crate::router::MATCH_NAME, "accessAs")];

/// Whether `class::method` is one of [`WRITTEN_ENUM_MEMBERS`].
#[must_use]
pub fn takes_written_enum(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    WRITTEN_ENUM_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose helper is handed the attribute payloads
/// the checker folded for every routed method, as an extra leading argument.
///
/// `Core\Router\Match::attribute<T>()` returns the one payload on the matched
/// route's method that satisfies the shape `T`
/// (`rule:routing/a-match-reads-an-attribute-as-data`). Which payload that is
/// for each method is decided while compiling, by the same fold
/// `Core\Attributes::get<T>` makes, so the call is handed an array from each
/// routed method's `Class::method` label to its payload. The helper reads the
/// matched row's label on the Rust side and looks it up there, so the label
/// never becomes a value the program holds.
///
/// **The array is always argument 0**, ahead of the receiver, for
/// [`WRITTEN_ENUM_MEMBERS`]' reason. The lowering builds it fresh for the call,
/// so `args: [N]` counts **one** more than [`CoreMethod::params`] does,
/// receiver included. No member is on this roster and another.
pub const ROUTE_ATTRIBUTE_MEMBERS: &[(&str, &str)] = &[(crate::router::MATCH_NAME, "attribute")];

/// Whether `class::method` is one of [`ROUTE_ATTRIBUTE_MEMBERS`].
#[must_use]
pub fn takes_route_attributes(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    ROUTE_ATTRIBUTE_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose helper is handed **where it was called**,
/// as an extra leading argument — the file, the one-based line and the
/// enclosing `Class::member` of the call.
///
/// Only the compiler knows where a call is, so the datum arrives as a constant
/// of the call: `nvs_ir::ir::InstKind::SourceConst` carries what
/// `nvs_ir::lower::Lowering::source` derived, `nvs-codegen` bakes
/// `nvs_runtime::source::encode`'s bytes into the unit, and the helper reads
/// them back through `nvs_runtime::source::of_operand`. A member on this roster
/// therefore has `args: [N]` **one more** than [`CoreMethod::params`] counts.
///
/// **Three rules put a member here**, and each wants the datum to send a reader
/// to a line of their own program.
/// `rule:errors/a-record-names-where-it-was-produced` makes a record name where
/// it was produced, which is `Core\Debug::dump` and `Core\Log::write`.
/// `rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`
/// groups every `Core\Debug` record by its call site, so `startProfile` and
/// `startTrace` name theirs in the spool line they write.
/// `rule:observability/metrics-three-members` fixes a metric name to one kind
/// on first use, so the call that disagrees with it throws naming **both**
/// sites — the one that fixed the kind and the one that did not match it —
/// and the first of those is a site the registry kept from an earlier call.
///
/// **The constant is always argument 0**, ahead of the receiver and of
/// everything the call wrote, which is [`WRITTEN_CLASS_MEMBERS`]' rule for its
/// own block and holds here for one more reason: `Core\Debug::dump` is
/// variadic, so a trailing slot would be one no reader of `args` can point at.
/// No member is on both rosters, and one that joined both would be deciding an
/// order between two blocks that each claim the front — a decision to take
/// then, not a collision to discover at a call site.
///
/// **The zero word is a producer with no call site**, which is the thunk a
/// callable reference synthesizes: that record is produced wherever the
/// callable is later invoked, and the envelope omits the field rather than
/// naming the line that wrote the reference.
///
/// **`Core\Debug::render` is deliberately not here.** It answers a *rendering*
/// — `rule:errors/debug-dump`'s nodes, without an envelope — so a source it was
/// handed would reach no reader, and a slot nothing reads is a slot that goes
/// wrong quietly.
pub const SOURCE_MEMBERS: &[(&str, &str)] = &[
    (crate::debug::NAME, "dump"),
    (crate::debug::NAME, "startProfile"),
    (crate::debug::NAME, "startTrace"),
    (crate::log::NAME, "write"),
    (crate::metrics::NAME, "increment"),
    (crate::metrics::NAME, "observe"),
    (crate::metrics::NAME, "setGauge"),
];

/// Whether `class::method` is one of [`SOURCE_MEMBERS`].
#[must_use]
pub fn takes_source(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    SOURCE_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose helper is handed **the class its call
/// site is inside**, as an extra trailing argument — the same
/// `nvs_ir::ir::InstKind::SourceConst` [`SOURCE_MEMBERS`] takes, read for its
/// enclosing `Class::member` half alone.
///
/// `rule:security/reflection-enforces-visibility` states its rule over the call
/// *site*, and a native member has no view of its caller: every question it can
/// ask of a receiver it was handed is a question about the receiver. So the
/// compiler supplies the answer as a constant of the call, which is what makes
/// it unforgeable — there is no argument position a program can write it in,
/// and no value it can reach that carries one. A member on this roster has
/// `args: [N]` **one more** than [`CoreMethod::params`] counts, receiver
/// included.
///
/// **The constant is always the last argument**, where [`SOURCE_MEMBERS`]' is
/// always argument 0, so the two rosters need no order decided between them: a
/// member on both reads the source at the front and the site at the back. A
/// trailing slot is affordable here and not there because no member on this
/// roster is variadic, which
/// `every_call_site_member_takes_a_fixed_argument_list` holds.
///
/// **The zero word is a call site inside no class at all** — a script frame, or
/// the thunk a callable reference synthesizes, which is invoked wherever it is
/// later passed rather than where it was written. Both read as *outside*, which
/// is the direction that fails closed: a reflective act attributed to no class
/// faces exactly the checks an out-of-class one faces.
///
/// **Three lowerings reach a `Core` member and every one of them emits this**,
/// which is what adding a member here owes: `nvs_ir::lower`'s instance-call and
/// static-call paths, and the callable-reference thunk that emits the zero
/// word. A path that skipped it would leave the helper reading the slot past
/// its own arguments — not a refusal but a slot nothing wrote.
pub const CALL_SITE_MEMBERS: &[(&str, &str)] = &[
    (crate::reflect::CLASS_INFO_NAME, "readableProperties"),
    (crate::reflect::CLASS_INFO_NAME, "get"),
    (crate::reflect::CLASS_INFO_NAME, "set"),
    (crate::reflect::CLASS_INFO_NAME, "constant"),
    (crate::reflect::CLASS_INFO_NAME, "call"),
    (crate::reflect::CLASS_INFO_NAME, "construct"),
];

/// Whether `class::method` is one of [`CALL_SITE_MEMBERS`].
#[must_use]
pub fn takes_call_site(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    CALL_SITE_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose helper is handed **what the compiler
/// prepared out of the literal it was written with**, as an extra leading
/// argument — `rule:expressions/intrinsic-list-is-closed`'s roster reaching the
/// runtime, and the one channel it has.
///
/// `nvs_types::intrinsics` reads a written literal against its member's grammar
/// while checking, and preparation is what that read leaves behind:
/// `nvs_stdlib::regex::Tier` for a pattern, a parsed plan for the grammars that
/// do not travel this yet. A member on this roster is handed that answer instead
/// of deriving it again at the first call, which is the *second* effect
/// `rule:expressions/preparation-preserves-behaviour` asks for — the first,
/// refusing a malformed literal while compiling, needs no channel at all.
///
/// **What travels is the durable fact, never the object.** A compiled regex is
/// an `Rc` on one core's thread-local cache and an artifact cannot hold one, so
/// what the constant carries is the word the fact encodes to — the tier, here —
/// and the runtime spends what is left. That bound is why this is a roster of
/// members rather than a table of automata, and `nvs_ir::ir::Prepared` is the
/// closed set of facts a word can be.
///
/// **Argument 0, ahead of everything, and it is there for every call site.** A
/// member on this roster whose pattern the program computed is handed
/// `nvs_stdlib::regex::PREPARED_NONE`, exactly as [`WRITTEN_CLASS_MEMBERS`]'
/// third slot is written either way: a helper reads one ABI rather than
/// branching on what its call site wrote, and a slot nothing wrote is what
/// `nvs_ir::lower::Lowering::prepared_constant` exists to prevent. The helper's
/// `args: [N]` therefore counts **one** more than [`CoreMethod::params`] does.
///
/// [`SOURCE_MEMBERS`] names the same position, and no member is on both rosters:
/// what a producer is handed is where it was *called*, and what a prepared
/// member is handed is what its own argument said. A member that ever wanted
/// each would take this word first, which is the order `nvs-ir` emits them in.
///
/// **One slot, several grammars.** A row's word is its own grammar's, and the
/// words are minted from one space — [`crate::regex::PREPARED_LINEAR`] and
/// [`crate::cldr::PREPARED_PATTERN`] are different integers — so a word that
/// reached the wrong helper decodes as nothing prepared rather than as that
/// helper's own fact. The zero is the only word every row spells alike.
pub const PREPARED_MEMBERS: &[(&str, &str)] = &[
    (crate::regex::NAME, "compile"),
    (crate::time::DATETIME_NAME, "format"),
    (crate::time::DATETIME_NAME, "parse"),
    (crate::time::DATE_NAME, "parse"),
    (crate::config::NAME, "get"),
    (crate::config::NAME, "set"),
    (crate::config::NAME, "restore"),
    (crate::cap::NAME, "has"),
    // Handed its namespace's capabilities, as `has` is.
    (crate::db::NAME, "open"),
    // `crate::test::APPLICATION_MEMBERS`, each handed the application's word.
    (crate::test::NAME, "answerCli"),
    (crate::test::NAME, "answerHttp"),
    (crate::test::NAME, "answerProcess"),
    (crate::test::NAME, "answerSocket"),
    (crate::test::NAME, "sentCli"),
    (crate::test::NAME, "sentHttp"),
    (crate::test::NAME, "sentSocket"),
    (crate::test::NAME, "tlsSession"),
    // `OWN_FILE_READS`, each handed the own-file word of its literal path.
    (crate::io::NAME, "read"),
    (crate::io::NAME, "readText"),
    (crate::io::NAME, "readBytes"),
    (crate::io::NAME, "lines"),
    (crate::io::NAME, "exists"),
    (crate::io::NAME, "isFile"),
    (crate::io::NAME, "isReadable"),
    (crate::io::NAME, "size"),
    (crate::io::NAME, "metadata"),
    (crate::io::NAME, "modifiedAt"),
];

/// Whether `class::method` is one of [`PREPARED_MEMBERS`].
#[must_use]
pub fn takes_prepared(class: &str, method: &str) -> bool {
    nvs_footprint::class(class);
    PREPARED_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The members that run no program code and never suspend, by class.
///
/// A `Core` member borrows its arguments. Program code a member runs, and
/// another task that runs while it waits, can replace the property an argument
/// was read from. So `nvs-ir` gives each shared argument of a member that is
/// **not** here a reference of its own for the length of the call
/// (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).
///
/// **A missing row costs one retain and one release, and a wrong row is a use
/// after free.** So a new member is not here until somebody reads its whole
/// implementation and finds no callback, no conversion of an object, no
/// release of an element and no wait. The list has only members cheap enough
/// for that pair to matter. A member that takes only numbers needs no row: a
/// number has no reference to hold.
///
/// **What it spends:** nothing at run time. A call that lowers scans it once.
pub const PLAIN_MEMBERS: &[(&str, &[&str])] = &[
    (
        r"Core\Str",
        &[
            "after",
            "afterPrefix",
            "at",
            "before",
            "beforeSuffix",
            "chunk",
            "codePoints",
            "compare",
            "contains",
            "countOf",
            "endsWith",
            "equals",
            "fold",
            "fromCodePoints",
            "graphemes",
            "indexOf",
            "isEmpty",
            "join",
            "lastIndexOf",
            "length",
            "lines",
            "lower",
            "lowerFirst",
            "normalize",
            "padEnd",
            "padStart",
            "parts",
            "repeat",
            "replace",
            "replaceAll",
            "replaceRange",
            "reverse",
            "slice",
            "split",
            "startsWith",
            "trim",
            "trimEnd",
            "trimStart",
            "upper",
            "upperFirst",
            "wrap",
        ],
    ),
    (
        r"Core\Arr",
        &[
            "count", "first", "firstKey", "hasKey", "isEmpty", "isList", "last", "lastKey",
        ],
    ),
    (
        crate::bytes::NAME,
        &[
            "at",
            "compare",
            "contains",
            "endsWith",
            "indexOf",
            "join",
            "length",
            "repeat",
            "slice",
            "startsWith",
        ],
    ),
    (r"Core\Html", &["escape"]),
];

/// Whether `class::method` can run program code or suspend while it still
/// reads its arguments: every member that is not one of [`PLAIN_MEMBERS`].
#[must_use]
pub fn runs_code(class: &str, method: &str) -> bool {
    !PLAIN_MEMBERS
        .iter()
        .any(|(owner, names)| *owner == class && names.contains(&method))
}

/// The members handed the classes their `propertyPath<T>` argument can reach,
/// as their **last** argument — `Core\Reflect::steps` is the one.
///
/// A path is only its dotted text at run time, so the member cannot find `T`
/// from its argument. The checker binds `T` from the argument's type, records
/// the classes reachable from it on the call (`nvs_types`'
/// `WrittenTypeArg::path_graph`), and `nvs-ir` passes them as the same encoded
/// string `as propertyPath<T>`'s run-time check reads. A call through a
/// callable value binds no `T`, and is handed the empty string. The helper's
/// `args: [N]` therefore counts one more than [`CoreMethod::params`] does.
///
/// **What it spends:** one constant string per call site, read once per
/// call. No member is on this roster and on [`CALL_SITE_MEMBERS`].
pub const PATH_GRAPH_MEMBERS: &[(&str, &str)] = &[(crate::reflect::NAME, "steps")];

/// Whether `class::method` is one of [`PATH_GRAPH_MEMBERS`].
#[must_use]
pub fn takes_path_graph(class: &str, method: &str) -> bool {
    PATH_GRAPH_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The members handed how many parameters the interface declares for each
/// method their answers name, as their **last** argument — `Core\Test::double`
/// and `Core\Test::partial`.
///
/// An answer may declare fewer parameters than its method
/// (`rule:testing/doubles`), while a call passes every argument the interface
/// declares. An interface's descriptor has no row for a method without a body,
/// so only the checker knows that number. It records the counts on the call
/// (`nvs_types`' `WrittenTypeArg::answered`), and `nvs-ir` passes them as one
/// string, a line `name count` for each method. The helper's `args: [N]`
/// therefore counts one more than [`CoreMethod::params`] and
/// [`WRITTEN_CLASS_MEMBERS`]' three do.
///
/// A callable reference to either member does not compile, because it names no
/// type argument (`E0442`).
///
/// **What it spends:** one constant string per call site, read once per call.
pub const ANSWERED_COUNT_MEMBERS: &[(&str, &str)] =
    &[(r"Core\Test", "double"), (r"Core\Test", "partial")];

/// Whether `class::method` is one of [`ANSWERED_COUNT_MEMBERS`].
#[must_use]
pub fn takes_answered_counts(class: &str, method: &str) -> bool {
    ANSWERED_COUNT_MEMBERS
        .iter()
        .any(|(owner, name)| *owner == class && *name == method)
}

/// The members handed **the id of their call site in the program's query site
/// table**, as their **last** argument — `rule:observability/a-query-span-names-its-call-site`.
///
/// Each sends a statement its call wrote, so the site names the line a trace
/// reader would change. `runTransaction` is not here: its `BEGIN` and `COMMIT` are
/// the library's text, and the statements inside it are sites of their own. The
/// schema members are not here for the same reason.
///
/// The id is one integer constant, `nvs_ir::ir::InstKind::QuerySiteConst`,
/// which `nvs-codegen` numbers across the program from one. The zero id names
/// no site, which is what the callable-reference thunk passes, because the
/// statement goes out wherever the callable is invoked. A helper reads the slot
/// only when its span is recorded (`crate::db::QueryWatch`), so a call nobody
/// traces reads nothing. Every owner shares one symbol per member, so the
/// helper's `args: [N]` counts one more than [`CoreMethod::params`] does on all
/// three.
///
/// **The last slot**, as [`CALL_SITE_MEMBERS`]' is, because no member here is
/// variadic and none is on that roster, which
/// `every_query_site_member_takes_a_fixed_argument_list` holds.
///
/// **What it spends:** one constant per call site in the compiled code, in
/// every mode, so a program's code does not depend on whether tracing is on.
pub const QUERY_SITE_MEMBERS: &[&str] = &[
    "query",
    "queryAs",
    "execute",
    "executeMany",
    "queryEach",
    "queryEachAs",
];

/// The bit of a [`QUERY_SITE_MEMBERS`] call's site word that says the call
/// binds no `secret` value, above the 32-bit site id.
///
/// The checker sets it where no argument's type contains `secret` and no
/// `secret` value was written inside an argument. A `Core\Db\DbError` from
/// such a call keeps the server's text as `serverMessage`
/// (`rule:core-classes/db-error`). The callable-reference thunk passes the zero
/// word, so a statement sent through a callable leaves the text out. **What it
/// spends:** one bit in a constant every call already passes, and one branch on
/// the error path.
pub const QUERY_SITE_PLAIN_BINDS: i64 = 1 << 32;

/// The low 32 bits of a site word, which are the site id the trace reads.
pub const QUERY_SITE_ID_MASK: i64 = 0xFFFF_FFFF;

/// The classes whose [`QUERY_SITE_MEMBERS`] take the site id: the connection,
/// the transaction it hands a callable, and the interface both implement.
pub const QUERY_SITE_OWNERS: &[&str] = &[
    crate::db::CONNECTION_NAME,
    crate::db::TRANSACTION_NAME,
    crate::db::QUERYABLE_NAME,
];

/// Whether `class::method` takes a query site id: a [`QUERY_SITE_MEMBERS`]
/// name on one of the [`QUERY_SITE_OWNERS`].
#[must_use]
pub fn takes_query_site(class: &str, method: &str) -> bool {
    QUERY_SITE_OWNERS.contains(&class) && QUERY_SITE_MEMBERS.contains(&method)
}

/// The members besides [`QUERY_SITE_MEMBERS`] whose calls a recorded request names by line
/// (`rule:observability/a-query-span-names-its-call-site`): an outbound HTTP call, a cache read or
/// write, a session read or write, and a member that opens a file.
///
/// The editor's lens reads this roster with [`records_site`] to find the calls it may show
/// figures on (`rule:ide/a-query-lens-shows-what-one-recorded-request-ran-at-a-site`), and the
/// lowering passes each call its site id as its last argument, as it does a
/// [`QUERY_SITE_MEMBERS`] call. Each is a fixed argument list, so the id has a position, and the
/// helper's `args: [N]` counts it. The helper reads it only when the request is recorded
/// (`crate::site::watched`). A call through a callable reference passes the zero id.
///
/// **What it spends:** one constant per call site in the compiled code, in every mode. The
/// editor tests one more short list per call.
pub const RECORDED_SITE_MEMBERS: &[(&str, &str)] = &[
    (crate::http::CLIENT_NAME, "get"),
    (crate::http::CLIENT_NAME, "post"),
    (crate::http::CLIENT_NAME, "put"),
    (crate::http::CLIENT_NAME, "patch"),
    (crate::http::CLIENT_NAME, "delete"),
    (crate::http::CLIENT_NAME, "head"),
    (crate::http::CLIENT_NAME, "request"),
    (crate::http::CLIENT_NAME, "openStream"),
    (crate::cache::STORE_NAME, "get"),
    (crate::cache::STORE_NAME, "getSecret"),
    (crate::cache::STORE_NAME, "put"),
    (crate::cache::STORE_NAME, "putSecret"),
    (crate::cache::STORE_NAME, "forget"),
    (crate::session::NAME, "get"),
    (crate::session::NAME, "getSecret"),
    (crate::session::NAME, "setShortLived"),
    (crate::session::NAME, "setLongLived"),
    (crate::session::NAME, "setShortLivedSecret"),
    (crate::session::NAME, "setLongLivedSecret"),
    (crate::session::NAME, "remove"),
    (crate::io::NAME, "open"),
    (crate::io::NAME, "read"),
    (crate::io::NAME, "readText"),
    (crate::io::NAME, "readBytes"),
    (crate::io::NAME, "lines"),
    (crate::io::NAME, "write"),
    (crate::io::NAME, "append"),
];

/// Whether a call of `class::method` is a site a recorded request names by line: a
/// [`takes_query_site`] member or one of [`RECORDED_SITE_MEMBERS`].
#[must_use]
pub fn records_site(class: &str, method: &str) -> bool {
    takes_query_site(class, method)
        || RECORDED_SITE_MEMBERS
            .iter()
            .any(|(owner, name)| *owner == class && *name == method)
}

/// The closed roster of members whose result a program must use, each with
/// the help line its diagnostic prints. A call to one written as a statement
/// of its own does not compile (`E_RESULT_NOT_USED`), and
/// `nvs_types::expr::check_expr_stmt` is the one place that checks it.
///
/// A member belongs here when its result is the only way to finish what the
/// call started, so a statement that throws the result away is always a
/// mistake. `Core\Process::spawn` is the one row: its handle is the only way to
/// call `wait()` or `kill()`, and `rule:core-classes/process-spawn` reports a
/// child nobody waited for or killed as an error when the program ends. This
/// roster moves the one case that is certain to compile time.
///
/// A roster rather than a field on [`CoreMethod`], for the reason
/// [`GENERIC_CLASSES`] gives, and keyed by the declaring class as
/// [`WRITTEN_CLASS_MEMBERS`] is, because that is the class
/// `nvs_types::expr::calls` resolves a call to. Only the statement is checked:
/// a result assigned to a variable that is never read compiles, because
/// telling that apart needs flow analysis this checker does not do.
pub const MUST_USE_MEMBERS: &[(&str, &str, &str)] = &[(
    crate::process::NAME,
    "spawn",
    "keep the handle in a variable, then call `wait()` or `kill()` on it before the program ends",
)];

/// The help line for `class::method` if it is one of [`MUST_USE_MEMBERS`].
#[must_use]
pub fn must_use_help(class: &str, method: &str) -> Option<&'static str> {
    nvs_footprint::class(class);
    MUST_USE_MEMBERS
        .iter()
        .find(|(owner, name, _)| *owner == class && *name == method)
        .map(|(_, _, help)| *help)
}

/// The closed roster of `Core`-owned **generic** classes, each with the type
/// parameters it declares, in order — the `Core\ObjectMap`/`ObjectSet`/`Heap`
/// collections first.
///
/// This is the other half of `rule:attributes/call-site-type-argument`'s rule on
/// type variables: user code gets an explicit type argument only where the
/// compiler owns the declaration, and for a `new` target that means this
/// table. `nvs_hir::interfaces::type_params` is the same roster for the
/// reserved *interfaces*, and answers the same shape for the same reason —
/// two tables rather than one because a `Core` class and a global interface
/// are resolved by different rules, not because the question differs.
///
/// **The names are positional and load-bearing.** `ObjectMap<K, V>` against
/// `ObjectSet<T>` is what the checker reads to tell a wrong count
/// (`E_TYPE_ARG_COUNT`) from a target that is not generic at all
/// (`E_TYPE_ARGS_NOT_GENERIC`), and the order is the order a call site's
/// arguments bind in — `ObjectMap<Tag, int>` keys on `Tag`.
///
/// A roster rather than a field on [`CoreClass`], for the reason
/// [`WRITTEN_CLASS_MEMBERS`] gives: it is three entries against every class
/// in [`CLASSES`], and a field would be empty on all the rest. An entry here
/// **need not be registered yet** — the arity is a property of this
/// roster, so the grammar and the checker can agree on it before the class's
/// own members land.
pub const GENERIC_CLASSES: &[(&str, &[&str])] = &[
    (r"Core\ObjectMap", &["K", "V"]),
    (r"Core\ObjectSet", &["T"]),
    (r"Core\Heap", &["T"]),
    (r"Core\Task\Channel", &["T"]),
    // The first row that is not one of the three collections: `Core\Db`'s result
    // set is generic in what a row hydrated into, and `Core\Db\Rows<Row>` — the
    // instance `query` answers with, spelled as a [`CoreTy::InstanceAt`] — is
    // the unhydrated case of the same class rather than a second one.
    (crate::db::ROWS_NAME, &["T"]),
    // `Core\Db`'s other result, and generic for the same reason at the other end of
    // the memory trade: a walk carries what each row was built into, a
    // `Core\Db\Row` for `stream` and the call site's own class for
    // `streamAs<T>`, so the two members answer one class at two arguments
    // rather than two classes with one iteration protocol each.
    (crate::db::STREAM_NAME, &["T"]),
    // `Core\Json::decodeEach<T>`'s walk, generic for the same reason as the
    // row above: each element is built into the type the call site wrote.
    (crate::json::ELEMENTS_NAME, &["T"]),
    // `Core\Json::encodeEach`'s walk, generic in its piece type for the reason
    // `Core\Csv\Rows` below is: `bytes`, or `tainted bytes` when the items carry
    // outside text, as `Core\Json::encode`'s answer is (`CELL_CLASSES`).
    (crate::json::PIECES_NAME, &["T"]),
    // `Core\Csv::rows`' walk, generic in its cell type: `string` for a file and
    // `tainted string` for request bytes, so the cells follow the source
    // (`CELL_CLASSES`).
    (crate::csv::ROWS_NAME, &["T"]),
    // `Core\Program::classes`' row: the listed type, the `create` signature
    // and the attribute declaration of `withAttribute`. The one entry with
    // defaults for its trailing parameters, in `GENERIC_DEFAULTS`.
    (crate::program::FOUND_CLASS_NAME, &["T", "C", "A"]),
];

/// What a written type fills in for a generic `Core` class's trailing
/// parameter it leaves out — [`GENERIC_DEFAULTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeDefault {
    /// `callable(): P`, over the type written for the class's parameter `P`.
    CallableReturning(&'static str),
    /// `null`.
    Null,
}

/// The defaults of a [`GENERIC_CLASSES`] entry's trailing parameters, last
/// parameter last. A written type may leave out any run of trailing
/// parameters that has a default, and a parameter without one is always
/// written.
///
/// `Core\Program\FoundClass` is the one entry (`rule:programs/classes`):
/// `FoundClass<T>` is `FoundClass<T, callable(): T, null>`, and
/// `FoundClass<T, C>` is `FoundClass<T, C, null>`. A roster beside
/// [`GENERIC_CLASSES`] rather than a third column on it, so the twelve
/// readers of that roster's arity stay as they are.
pub const GENERIC_DEFAULTS: &[(&str, &[TypeDefault])] = &[(
    crate::program::FOUND_CLASS_NAME,
    &[TypeDefault::CallableReturning("T"), TypeDefault::Null],
)];

/// The defaults of `class`'s trailing type parameters, or an empty slice.
#[must_use]
pub fn class_type_defaults(class: &str) -> &'static [TypeDefault] {
    GENERIC_DEFAULTS
        .iter()
        .find(|(name, _)| *name == class)
        .map_or(&[], |(_, defaults)| *defaults)
}

/// The generic `Core` classes whose type arguments are slices of the bytes a
/// contagious member read. A tainted argument to that member taints each
/// argument of the instance it returns, as it taints an array's element:
/// `Core\Csv::rows` over a part returns `Core\Csv\Rows<tainted string>`.
///
/// A roster, because most generic classes hold what the program put in them,
/// such as a `Core\ObjectSet`, and a tainted argument to a member says nothing
/// about those.
///
/// `Core\Json\Pieces` is the second row. Its pieces are the text of the items
/// the call walked, so they carry that text's qualifier as `encode`'s
/// `string` does: `Core\Json::encodeEach` returns `Core\Json\Pieces<bytes>`,
/// and `Core\Json\Pieces<tainted bytes>` when an item can hold outside text
/// (`nvs_types::expr::quals::encodes_outside_text`).
pub const CELL_CLASSES: &[&str] = &[crate::csv::ROWS_NAME, crate::json::PIECES_NAME];

/// Whether `class` is one of [`CELL_CLASSES`].
#[must_use]
pub fn holds_cells_of_its_source(class: &str) -> bool {
    CELL_CLASSES.contains(&class)
}

/// Every `Core` class a `foreach` can walk, and the element its
/// `Iterable<T>` is fixed at — `nvs_types::core_lib` seeds one
/// `ClassSignature::implements` entry per row.
///
/// A roster rather than a field on [`CoreClass`] for the reason
/// [`GENERIC_CLASSES`] is one: three rows out of forty-odd classes, and a
/// field would be `&[]` on every other line of a table already long enough to
/// read badly. The element may be one of that class's own type variables — a
/// map iterates its keys, so `Core\ObjectMap<K, V>` is `Iterable<K>` — and
/// `nvs_types::expr::iteration` substitutes the receiver's own arguments in
/// before a binding is checked against it, exactly as a member's return type
/// already is.
///
/// The *runtime* half is `nvs_stdlib::instance`'s dispatch roster: this table
/// says the checker will let a `foreach` compile, that one says what the
/// receiver answers `iterate()` with. A row added here without one there is a
/// program that type-checks and faults, so the two are kept in step by
/// `an_iterable_class_answers_the_iteration_protocol`.
pub const ITERABLES: &[(&str, &CoreTy)] = &[
    (r"Core\ObjectMap", &CoreTy::Var("K")),
    (r"Core\ObjectSet", &CoreTy::Var("T")),
    (r"Core\Heap", &CoreTy::Var("T")),
    (r"Core\Task\Channel", &CoreTy::Var("T")),
    // The first row whose element is a concrete type rather than one of the
    // receiver's own type variables: `Core\IO::lines` answers a walk over the
    // lines of a file, and a line is a `string` whatever the file was.
    (crate::io::LINES_NAME, &CoreTy::Str),
    // And a walked tree gives one `Core\IO\Entry` per step, whatever the
    // tree held.
    (
        crate::io::WALK_NAME,
        &CoreTy::Instance(crate::io::ENTRY_NAME),
    ),
    // `Core\IO::stdinStream`'s chunks, `tainted` as `stdin`'s text is: the
    // bytes are whatever the invoker piped in.
    (crate::io::STDIN_STREAM_NAME, &CoreTy::TaintedBytes),
    // A remote listing and a remote walk give one `Core\FileTransfer\Entry`
    // per step, and a remote file's chunks are `tainted`: the server chose them.
    (
        crate::file_transfer::LISTING_NAME,
        &CoreTy::Instance(crate::file_transfer::ENTRY_NAME),
    ),
    (
        crate::file_transfer::WALK_NAME,
        &CoreTy::Instance(crate::file_transfer::ENTRY_NAME),
    ),
    (crate::file_transfer::CHUNKS_NAME, &CoreTy::TaintedBytes),
    // A streamed reply's three framings, whose elements are `tainted` for the
    // reason every byte of a reply is: pinning says where the octets came from
    // and nothing about what is in them.
    (
        crate::http::stream::EVENTS_NAME,
        &CoreTy::Instance(crate::http::stream::EVENT_NAME),
    ),
    (crate::http::stream::LINES_NAME, &CoreTy::TaintedStr),
    (crate::http::stream::CHUNKS_NAME, &CoreTy::TaintedBytes),
    // One zip entry's chunks, `tainted` as every octet of an archive is.
    (crate::zip::CHUNKS_NAME, &CoreTy::TaintedBytes),
    // `rule:core-classes/db-statement-members`' `Db\Rows` under `foreach ($rows as Row
    // $row)`: a result set walks what it is already holding, which is its own `T` — a `Core\Db\Row` for `query`
    // and the hydrated class for `queryAs<T>`. Back to one of the receiver's
    // own variables, like the three collections above, because `Core\Db`'s `Rows`
    // and `Rows<T>` are one generic class and not two.
    (crate::db::ROWS_NAME, &CoreTy::Var("T")),
    // `Core\Db`'s `stream(): Iterable<Db\Row>` and `streamAs<T>(): Iterable<T>`,
    // which are one class at two arguments as the row above is: a walk yields
    // what it was opened to build, so the element is the receiver's own
    // variable and `nvs_types::expr::iteration` substitutes the argument in.
    (crate::db::STREAM_NAME, &CoreTy::Var("T")),
    // `Core\Request`'s `bodyStream(): Iterable<bytes>`, with the qualifier `body()`
    // puts on the same octets: a chunk of a request body is `tainted` whatever
    // the body held, so this is a concrete element like the two `Core\IO` rows
    // above and never one of a receiver's own variables.
    (crate::request::BODY_STREAM_NAME, &CoreTy::TaintedBytes),
    // `Core\Ldap\Connection`'s `search(): Entries`, which yields a `Core\Ldap\Entry`
    // whatever the search selected.
    (
        crate::ldap::ENTRIES_NAME,
        &CoreTy::Instance(crate::ldap::ENTRY_NAME),
    ),
    // And `Core\Ldap\Connection`'s `changes(): Changes`, for the same reason.
    (
        crate::ldap::CHANGES_NAME,
        &CoreTy::Instance(crate::ldap::ENTRY_NAME),
    ),
    // `rule:http-server/an-upload-is-received-only-through-files`'s `files(): Iterable<Part>`. A concrete element again, and
    // the first one that is an *instance* rather than a scalar: what a
    // multipart body yields is a `Core\Request\Part` whatever the upload was,
    // so there is no receiver variable for it to be one of.
    (
        crate::request::FILES_NAME,
        &CoreTy::Instance(crate::request::PART_NAME),
    ),
    // `Core\Csv`'s `rows(): Core\Csv\Rows<T>`. A record is an `array<T>`, keyed
    // by the header's names or by column index, and `T` is the cell type the
    // source gave: `string` for a file, `tainted string` for request bytes.
    (crate::csv::ROWS_NAME, &CoreTy::Array(&CoreTy::Var("T"))),
    // `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s `content(): Iterable<bytes>`, whose element is the body
    // walk's exactly: a chunk of an upload is a chunk of a request body with a
    // delimiter search in front of it, and `tainted` for the same reason.
    (crate::request::PART_CONTENT_NAME, &CoreTy::TaintedBytes),
    // `Core\Json::decodeEach<T>`'s walk yields the receiver's own `T`, as
    // `Core\Db\Stream` does. `encodeEach`'s yields its own `T` too: the
    // document's text as `bytes`, qualified as `Core\Json::encode`'s `string`
    // is for the same items (`CELL_CLASSES`).
    (crate::json::ELEMENTS_NAME, &CoreTy::Var("T")),
    (crate::json::PIECES_NAME, &CoreTy::Var("T")),
    // `Core\Markdown::toHtmlEach`'s walk yields each block group's HTML.
    (
        crate::markdown::GROUPS_NAME,
        &CoreTy::Instance(crate::html::MARKUP_NAME),
    ),
];

/// Every `Core` class a `foreach` with a key binding can walk, and the key and
/// value its `KeyedIterable<K, V>` is fixed at (`rule:iteration/keyed-interfaces`).
/// `nvs_types::core_lib` seeds one `ClassSignature::implements` entry per row,
/// beside the class's [`ITERABLES`] row.
///
/// `Core\ObjectMap` is the one row: a set, a heap and a channel have no value
/// apart from their element. Each entry is one of the class's own type
/// variables, which `nvs_types::expr::iteration` substitutes the receiver's
/// arguments into, as it does for [`ITERABLES`].
///
/// The runtime half is the class's `iterateKeyed` dispatch row, which
/// `every_keyed_iterable_class_answers_the_keyed_protocol` keeps in step with
/// this table once the keyed loop runs.
pub const KEYED_ITERABLES: &[(&str, &CoreTy, &CoreTy)] =
    &[(r"Core\ObjectMap", &CoreTy::Var("K"), &CoreTy::Var("V"))];

/// The key and value types `class`'s `KeyedIterable<K, V>` is fixed at, or
/// `None` when it is not one of [`KEYED_ITERABLES`].
#[must_use]
pub fn keyed_iterable_entry(class: &str) -> Option<(&'static CoreTy, &'static CoreTy)> {
    nvs_footprint::class(class);
    KEYED_ITERABLES
        .iter()
        .find(|(name, _, _)| *name == class)
        .map(|(_, key, value)| (*key, *value))
}

/// The element type `class`'s `Iterable<T>` is fixed at, or `None` when it is
/// not one of [`ITERABLES`].
#[must_use]
pub fn iterable_element(class: &str) -> Option<&'static CoreTy> {
    nvs_footprint::class(class);
    ITERABLES
        .iter()
        .find(|(name, _)| *name == class)
        .map(|(_, elem)| *elem)
}

/// The `Core` classes whose instance is a source of request bytes:
/// `rule:core-api/a-member-takes-the-source-the-program-holds`'s carriers of
/// `tainted` into a contagious result. A `Core\IO\File` is not one, as the
/// text `Core\IO::read` gives is not tainted.
pub const TAINTED_SOURCES: &[&str] = &[crate::request::PART_NAME, crate::request::BODY_STREAM_NAME];

/// Whether an instance of `class` carries `tainted` bytes into a contagious
/// result: one of [`TAINTED_SOURCES`], or a class whose [`ITERABLES`] row
/// fixes a `tainted` element, such as `Core\Request\PartContent`.
///
/// It reads [`ITERABLES`] directly rather than through [`iterable_element`],
/// because the checker asks it of every class type it meets, and
/// [`iterable_element`] counts a use of the class it is asked about.
#[must_use]
pub fn carries_tainted_bytes(class: &str) -> bool {
    TAINTED_SOURCES.contains(&class)
        || ITERABLES.iter().any(|(name, elem)| {
            *name == class
                && matches!(
                    elem,
                    CoreTy::TaintedStr
                        | CoreTy::TaintedBytes
                        | CoreTy::SecretTaintedStr
                        | CoreTy::SecretTaintedBytes
                )
        })
}

/// Whether `class`'s `toString` row answers `tainted` text, such as
/// `Core\Ldap\Filter`, whose values came from the program's input.
///
/// `.`, an interpolation and `as string` render an instance through that row
/// without a call the program writes, so the checker counts such an instance
/// as tainted text wherever it goes (`rule:security/taint-propagation`).
#[must_use]
pub fn renders_tainted_text(class: &str) -> bool {
    CLASSES
        .iter()
        .find(|declared| declared.name.eq_ignore_ascii_case(class))
        .and_then(|declared| declared.members().find(|member| member.name == "toString"))
        .is_some_and(|member| {
            matches!(
                member.return_ty,
                CoreTy::TaintedStr
                    | CoreTy::TaintedBytes
                    | CoreTy::SecretTaintedStr
                    | CoreTy::SecretTaintedBytes
            )
        })
}

/// Whether an instance of `class` carries no text of its own, so a value of it
/// is clean wherever it goes (`rule:security/taint-propagation`).
///
/// It is every class [`CLASSES`] declares, except [`carries_tainted_bytes`]'s
/// sources and [`CELL_CLASSES`]. A `Core` instance has no property a program
/// can reach ([`CoreTy::Instance`]), so its text leaves only through its
/// members, and each member's row says what its answer carries. A class whose
/// `toString` answers `tainted` text is not one of them
/// ([`renders_tainted_text`]). A `Core` name that no row declares answers
/// `false`, so the checker counts it as tainted.
///
/// It reads [`CLASSES`] directly for [`carries_tainted_bytes`]'s reason, and
/// compares without regard to ASCII case, as the compiler compares a name.
#[must_use]
pub fn instance_carries_no_text(class: &str) -> bool {
    !carries_tainted_bytes(class)
        && !renders_tainted_text(class)
        && !holds_cells_of_its_source(class)
        && CLASSES
            .iter()
            .any(|declared| declared.name.eq_ignore_ascii_case(class))
}

/// Whether `class` satisfies `rule:classes/comparable`'s
/// `Comparable`, so `<`/`<=`/`>`/`>=`/`<=>` order two of its instances.
///
/// **Asked of the member roster, never of a list.** A `Core` class writes no
/// `implements` clause and `Comparable`'s whole content is one signature, so
/// the row *is* the declaration: an instance `compareTo` taking one argument
/// of this same class and answering `int` is exactly what the interface
/// requires, and a class carrying that row cannot be un-`Comparable`. A roster
/// beside it would be a second copy of the same fact, wrong the first time a
/// domain module adds the member without it.
///
/// The `self`-typed parameter is load-bearing rather than decoration: `rule:classes/ordering-lowers-to-compare-to` refuses a comparison across classes, so a `compareTo` taking anything
/// else answers a different question and is not this interface's member.
#[must_use]
pub fn implements_comparable(class: &str) -> bool {
    nvs_footprint::class(class);
    CLASSES
        .iter()
        .find(|found| found.name == class)
        .is_some_and(comparable)
}

/// Whether `==` compares an instance of `class` by value: one of the classes
/// [`value_slots`] lists. Every other class, user or `Core`, compares by
/// identity (`rule:expressions/object-identity-equality`).
#[must_use]
pub fn compares_by_value(class: &str) -> bool {
    value_slots().any(|(name, _)| name == class)
}

/// Every class `==` compares by value, with the slots it compares: the six
/// `Core\Time` value classes of `crate::time::VALUE_SLOTS`, and
/// `Core\Queue\Id`. `crate::instance` puts each list on the class's
/// descriptor, and [`compares_by_value`] tells the checker.
pub(crate) fn value_slots() -> impl Iterator<Item = (&'static str, &'static [usize])> {
    crate::time::VALUE_SLOTS
        .into_iter()
        .chain([crate::queue::ID_VALUE_SLOTS])
}

/// [`implements_comparable`] for a class already in hand.
fn comparable(class: &CoreClass) -> bool {
    class.instance.iter().any(|member| {
        member.name == nvs_runtime::COMPARE_TO
            && matches!(member.params, [CoreTy::Instance(param)] if *param == class.name)
            && matches!(member.return_ty, CoreTy::Int)
    })
}

/// The symbol of `class`'s `compareTo` — the implementation half of
/// [`implements_comparable`], and `None` for every class that declares no such
/// member.
///
/// Factored out for [`render_symbol`]'s reason, over the other of the two
/// members the engine reaches by name: `crate::instance` puts this address on
/// the class's own descriptor, so a `Core` object ordered through an erased
/// operand — the `Core\Heap` holding it, which knows no class — compares
/// through the very implementation this registry told the *checker* it would.
/// Asked of [`implements_comparable`]'s own test rather than of the roster
/// directly, so a row that answers the interface and a row that is merely
/// spelled like it cannot part company here. It takes the class rather than
/// its name, so a walk over the roster does not search it again for each class.
#[must_use]
pub(crate) fn compare_member(class: &CoreClass) -> Option<&'static str> {
    if !comparable(class) {
        return None;
    }
    class
        .instance
        .iter()
        .find(|member| member.name == nvs_runtime::COMPARE_TO)
        .map(|member| member.symbol)
}

/// Whether `class` implements `Parses` — `rule:expressions/try-parse`'s pair,
/// asked of the member roster for [`implements_comparable`]'s reason and no
/// other: a `Core` class writes no `implements` clause, so the two rows *are*
/// the declaration, and a roster beside them would be a second copy of the same
/// fact.
///
/// **The rule's three conditions are exactly what this encodes.** `parse` takes
/// one `string` and nothing else, so a row carrying a format or an options bag
/// beside the text answers a different question and is not this member.
/// `tryParse` is `parse` with the throw caught, so it takes that same one
/// parameter and answers the nullable of the same class — a nullable over
/// anything else is a different pair. And the spelling is `parse`/`tryParse`,
/// which is what the two name comparisons are.
///
/// **The classification is load-bearing rather than decoration.**
/// `Parses::parse` declares `tainted string $s`, and
/// `nvs_types::expr::quals`' `admits_tainted_argument` lets a tainted argument
/// through a [`Qual::Contagious`] parameter only where the *result* can carry
/// the qualifier back out — which an object never can, since `tainted` is a
/// property of `string` and `bytes` and not of a class. A `Contagious` row
/// would therefore refuse the interface's own argument type, and
/// [`Qual::Neutral`] is the one mark that both admits the text and says what is
/// true of what comes back: the parse checked it, and the object carries none
/// of it.
#[must_use]
pub fn implements_parses(class: &str) -> bool {
    nvs_footprint::class(class);
    CLASSES
        .iter()
        .find(|found| found.name == class)
        .is_some_and(parses)
}

/// [`implements_parses`] for a class already in hand.
fn parses(found: &CoreClass) -> bool {
    fn reads_one_text(member: &CoreMethod) -> bool {
        matches!(member.params, [CoreTy::Text(Qual::Neutral)]) && member.defaults.is_empty()
    }

    let class = found.name;
    let parses = found.methods.iter().any(|member| {
        member.name == "parse"
            && reads_one_text(member)
            && matches!(member.return_ty, CoreTy::Instance(answered) if answered == class)
    });
    let tries = found.methods.iter().any(|member| {
        member.name == "tryParse"
            && reads_one_text(member)
            && matches!(
                member.return_ty,
                CoreTy::Nullable(CoreTy::Instance(answered)) if *answered == class
            )
    });
    let formats = found.instance.iter().any(is_format);
    parses && tries && formats
}

/// Whether `member` is the `format` `Parses` requires: an instance member
/// taking nothing and answering a `string`.
fn is_format(member: &CoreMethod) -> bool {
    member.name == nvs_runtime::FORMAT
        && member.params.is_empty()
        && matches!(member.return_ty, CoreTy::Str)
}

/// The symbol of `class`'s `format` — the implementation half of
/// [`implements_parses`], and `None` for every class that is not a `Parses`.
///
/// [`compare_member`]'s twin, for `Parses`'s one instance member:
/// `crate::instance` puts this address on the class's own descriptor, so a
/// call of `$value->format()` on a `Parses $value` that holds a `Core` object
/// runs the very member this registry told the checker satisfies the
/// interface.
#[must_use]
pub(crate) fn format_member(class: &CoreClass) -> Option<&'static str> {
    if !parses(class) {
        return None;
    }
    class
        .instance
        .iter()
        .find(|member| is_format(member))
        .map(|member| member.symbol)
}

/// `parse` of a `Core` class that [`implements_parses`], called on one text value, or `None`
/// when `class` is not such a class.
///
/// A route value and a command value typed at a `Parses` class are bound by calling the class's
/// `parse` by name (`crate::router`'s `parsed`, `crate::command`'s `parse_each`). That call
/// looks the class up in the program's own class table, which holds no `Core` class, so those
/// sites ask here first. `Core\Uuid` has no arm: the matcher and the command reader convert it
/// themselves and never call its `parse`.
pub(crate) fn core_parse(
    class: &str,
    text: nvs_runtime::Value,
) -> Option<Result<nvs_runtime::Value, nvs_runtime::Fault>> {
    match class {
        crate::queue::ID_NAME => Some(crate::queue::parse_id_value(text)),
        _ => None,
    }
}

/// The type parameters `class` declares, in order — `None` when it is not one
/// of [`GENERIC_CLASSES`], which is every other name in the program.
#[must_use]
pub fn class_type_params(class: &str) -> Option<&'static [&'static str]> {
    nvs_footprint::class(class);
    GENERIC_CLASSES
        .iter()
        .find(|(name, _)| *name == class)
        .map(|(_, params)| *params)
}

/// Looks a `Core`-owned enum up by its fully-qualified name, which for an
/// enum a class owns is `Core\Arr::Order` ([`CoreEnum::name`]).
#[must_use]
pub fn core_enum(name: &str) -> Option<&'static CoreEnum> {
    nvs_footprint::class(name);
    ENUMS.iter().find(|found| found.name == name)
}

/// `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key`'s
/// obligation, as the two option names it is written over: a member whose verb
/// repeats an *effect* may ask for retries only alongside an idempotency key.
///
/// Two names rather than a `bool` so that the checker reporting it holds no
/// copy of either spelling — the rows and the rule read the same
/// `crate::http` constants, which is the arrangement [`CoreOption`]'s own docs
/// ask for wherever a name is stated twice.
#[derive(Clone, Copy, Debug)]
pub struct IdempotentRetry {
    /// The option that turns retries on. Written at a call site, it is what
    /// makes the key compulsory; **left out it obliges nothing**, because an
    /// omitted count is not a retry — no `[http.client]` figure turns one on
    /// behind the call, so there is no second attempt for a key to identify.
    pub asks: &'static str,
    /// The option that must accompany it, sent as `Idempotency-Key` and
    /// identical across attempts.
    pub key: &'static str,
}

/// Whether `class::member` carries [`IdempotentRetry`]'s obligation — `None`
/// for every member that retries freely, which is every other one in `Core`.
///
/// Asked by name for [`implements_comparable`]'s reason: a `Core` row has no
/// cell for a rule this narrow, and a flag on [`CoreMethod`] would be a column
/// six hundred rows wide to say one thing about one of them. The roster is
/// `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key`'s: the
/// verbs that repeat an effect rather than restate a question, which
/// is `post` and `patch` and nothing else `Core\Http\Client` offers.
#[must_use]
pub fn idempotent_retry_rule(class: &str, member: &str) -> Option<IdempotentRetry> {
    nvs_footprint::class(class);
    (class == crate::http::CLIENT_NAME && matches!(member, "post" | "patch")).then_some(
        IdempotentRetry {
            asks: crate::http::RETRY_ATTEMPTS_OPTION,
            key: crate::http::RETRY_KEY_OPTION,
        },
    )
}

/// `rule:http-server/an-outbound-request-carries-one-body`'s one-body rule, as
/// the key names it is written over — [`IdempotentRetry`]'s shape, for its
/// reason: the checker that reports the refusal holds no copy of a spelling that
/// `crate::http`'s [`CoreOption`]s declare.
#[derive(Clone, Copy, Debug)]
pub struct RequestBody {
    /// The keys a body may be written under, of which at most one may appear at
    /// a call.
    pub keys: &'static [&'static str],
    /// The one of [`Self::keys`] that carries raw octets, and so the only one
    /// [`Self::content_type`] has anything to say about.
    pub raw: &'static str,
    /// The key that types those octets and says nothing on its own.
    pub content_type: &'static str,
    /// Whether this member's verb carries no body at all, which makes any of
    /// [`Self::keys`] a refusal rather than a choice.
    pub bodyless: bool,
}

/// Which body keys `class::member` accepts — `None` for every member that takes
/// no body option, which is every other one in `Core`.
///
/// Asked by name for [`idempotent_retry_rule`]'s reason, and it answers `Some`
/// for a member that accepts a body as well as for one that refuses every key:
/// `get` and `head` are the verbs `rule:http-server/an-outbound-request-carries-one-body`
/// has no body for, and a rule that answered `None` for them would read as "this
/// member is outside the rule" where what is meant is "this member's answer is
/// no".
///
/// `request` is in the roster and is `bodyless: false`, which is the half of
/// the rule a call site can still be held to when the verb is an argument: two
/// keys written at once, or a `contentType` typing octets that are not there,
/// are wrong under every verb. Whether *that* verb carries a body at all is
/// asked at the call instead, by `crate::http`'s `judge_verb`.
#[must_use]
pub fn request_body_rule(class: &str, member: &str) -> Option<RequestBody> {
    nvs_footprint::class(class);
    // `Core\Test::request` takes the client's body keys
    // (`rule:testing/in-process-request`), so the same two mistakes do not
    // compile there. Its verb is an argument, as `request`'s is.
    let client = class == crate::http::CLIENT_NAME
        && matches!(
            member,
            "get" | "post" | "put" | "patch" | "delete" | "head" | "request"
        );
    let test = class == crate::test::NAME && member == "request";
    (client || test).then_some(RequestBody {
        keys: crate::http::BODY_OPTIONS,
        raw: crate::http::BODY_OPTION,
        content_type: crate::http::CONTENT_TYPE_OPTION,
        bodyless: matches!(member, "get" | "head"),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// A row of [`PLAIN_MEMBERS`] is a promise that the member runs no program code. No member
    /// that takes a callable, an object or a value of any type can make it.
    #[test]
    fn every_plain_member_exists_and_takes_nothing_that_runs_code() {
        fn may_run_code(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Callable
                | CoreTy::MethodRef
                | CoreTy::ShapeOfCallables(_)
                | CoreTy::CallableSig(..)
                | CoreTy::Mixed
                | CoreTy::Object
                | CoreTy::Instance(_)
                | CoreTy::InstanceAt(..)
                | CoreTy::Iterated(_)
                | CoreTy::Var(_) => true,
                // The array readers give an element back and never look into it.
                CoreTy::Array(elem) => !matches!(elem, CoreTy::Var(_)) && may_run_code(elem),
                CoreTy::Nullable(inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Alias(_, inner)
                | CoreTy::Dispatched(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Bounded(_, inner) => may_run_code(inner),
                CoreTy::Union(arms) => arms.iter().any(may_run_code),
                CoreTy::Options(options) => options.iter().any(|option| may_run_code(&option.ty)),
                _ => false,
            }
        }
        let mut wrong = Vec::new();
        for (owner, names) in PLAIN_MEMBERS {
            let class = class(owner).expect("a plain member's class is in the registry");
            for name in *names {
                let Some(member) = class.members().find(|member| member.name == *name) else {
                    wrong.push(format!("{owner}::{name} does not exist"));
                    continue;
                };
                if member.params.iter().any(may_run_code) {
                    wrong.push(format!("{owner}::{name} takes a value that can run code"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The checker runs its `Core` member hooks only for a class under `Core`, so a row outside
    /// that namespace would lose every hook its members are matched by.
    #[test]
    fn every_registry_class_is_under_core() {
        let outside: Vec<&str> = CLASSES
            .iter()
            .map(|class| class.name)
            .filter(|name| !name.starts_with("Core\\"))
            .collect();
        assert!(outside.is_empty(), "{outside:?}");
    }

    /// A class's signatures name the classes its members take and return, so a program typed
    /// against `Core\Process` is recorded as using `Core\Process\Result` too.
    #[test]
    fn a_signature_use_records_the_classes_its_members_name() {
        let named = signature_classes("core\\process");
        assert!(named.contains(&"Core\\Process\\Result"), "{named:?}");
        assert!(!named.contains(&"Core\\Process"), "{named:?}");
        let ((), lines) = nvs_footprint::capture(|| record_signature("Core\\Process"));
        assert_eq!(
            lines.first().map(String::as_str),
            Some("class\tCore\\Process")
        );
        assert!(
            lines.contains(&"class\tCore\\Process\\Result".to_string()),
            "{lines:?}"
        );
        assert!(signature_classes("App\\Helper").is_empty());
    }

    /// `rule:expressions/try-parse`: a class with a `tryParse` declares no `isValid`,
    /// because `Core\Uri::isValid($s)` and `Core\Uri::tryParse($s) != null`
    /// are one predicate and R17 keeps one spelling of it. Named for
    /// `Core\Uri` because that is the one where the deletion cost something:
    /// its `isValid` asked the *narrower* "is this an absolute URI", which is
    /// now `->scheme() != null` on the parsed value — one reader call rather
    /// than a second implementation of the grammar, which is the drift
    /// `rule:expressions/nullable-conversion` cites CVE-2024-5458 for.
    #[test]
    fn core_uri_declares_no_is_valid_member() {
        for name in TRY_PARSE_CLASSES {
            let class = class(name).expect("a `tryParse` class is registered");
            assert!(
                class.members().all(|method| method.name != "isValid"),
                "{name} still declares `isValid`"
            );
        }
    }

    /// `rule:expressions/try-parse`'s three conditions, held mechanically: the class has a
    /// `parse` taking exactly one `string` and answering with one of itself,
    /// its `tryParse` takes the same one `string` and answers the **nullable**
    /// of that, and the spelling is `tryParse` — the only `try…` R5 admits.
    ///
    /// What this cannot check is condition 2, that `tryParse` *is* `parse`
    /// plus a caught throw rather than a second implementation. That one is
    /// held by each helper being three lines over the other's own reader, and
    /// by the conformance cases asserting the two agree on the same inputs.
    #[test]
    fn a_try_parse_is_its_own_class_parse_made_nullable() {
        for name in TRY_PARSE_CLASSES {
            let class = class(name).expect("a `tryParse` class is registered");
            let member = |wanted: &str| {
                class
                    .members()
                    .find(|method| method.name == wanted)
                    .unwrap_or_else(|| panic!("{name} declares no `{wanted}`"))
            };
            let (parse, try_parse) = (member("parse"), member("tryParse"));
            for (method, what) in [(parse, "parse"), (try_parse, "tryParse")] {
                assert!(
                    matches!(method.params, [one] if one.is_text_like()),
                    "{name}::{what} takes something other than one `string`"
                );
            }
            assert!(
                matches!(parse.return_ty, CoreTy::Instance(answered) if answered == *name),
                "{name}::parse does not answer with one"
            );
            assert!(
                matches!(
                    try_parse.return_ty,
                    CoreTy::Nullable(CoreTy::Instance(answered)) if answered == name
                ),
                "{name}::tryParse does not answer `?{name}`"
            );
        }
    }

    /// R5's ban is otherwise total: `tryParse` is the one `try…` in the whole
    /// registry, and `…OrNull`, `…Safe` and `…Ex` have no members at all. A
    /// name is worth this much because the ban is what stops the exception
    /// growing back into PHP's `from`/`tryFrom` habit one member at a time.
    #[test]
    fn no_member_spells_a_banned_non_throwing_variant() {
        for class in CLASSES {
            for method in class.members() {
                let name = method.name;
                assert!(
                    !(name.starts_with("try") && name != "tryParse"),
                    "{}::{name} spells a `try…` `rule:core-api/shape-rules` R5 bans",
                    class.name
                );
                // R5's `…Safe` ban reads the suffix as a claim about *failure*,
                // and `rule:core-classes/schema-apply-capability`'s `applySafe` is the one member where it is
                // an adjective of the subject instead: it is named for the
                // grade of the steps it will run, throws where its sibling
                // `applyIncludingRisky` does not, and is the more refusing of
                // the two. R5's own cell records the exception, which is why
                // this is one spelling and not a list to grow.
                let adjective = class.name == crate::db::SCHEMA_NAME && name == "applySafe";
                assert!(
                    adjective
                        || (!name.ends_with("OrNull")
                            && !name.ends_with("Safe")
                            && !name.ends_with("Ex")),
                    "{}::{name} spells a non-throwing variant `rule:core-api/shape-rules` R5 bans",
                    class.name
                );
            }
        }
    }

    /// Every registered name is one the naming rules allow: a
    /// class under `Core`, a `camelCase` member (`rule:core-api/identifier-casing`), and no leading
    /// underscore anywhere (`rule:classes/no-leading-underscore-identifiers`). Cheap, and it catches a paste error in
    /// a table that will grow to several hundred rows.
    #[test]
    fn every_registered_name_follows_the_casing_rules() {
        for class in CLASSES {
            assert!(
                class.name.starts_with(r"Core\"),
                "{} is not under Core",
                class.name
            );
            for segment in class.name.split('\\') {
                assert!(
                    segment.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{segment} is not PascalCase"
                );
            }
            for method in class.members() {
                assert!(
                    method.name.starts_with(|c: char| c.is_ascii_lowercase()),
                    "{}::{} is not camelCase",
                    class.name,
                    method.name
                );
            }
        }
    }

    /// A [`GENERIC_CLASSES`] entry declares at least one parameter, and no
    /// two of a class's parameters share a name. An empty list would make
    /// `Foo<>` the only accepted spelling, and a repeated name would make the
    /// positional binding ambiguous — both are paste errors rather than
    /// designs, and this is the only place either can be caught.
    #[test]
    fn a_generic_class_declares_distinct_named_parameters() {
        for (name, params) in GENERIC_CLASSES {
            assert!(!params.is_empty(), "{name} declares no type parameter");
            for (i, param) in params.iter().enumerate() {
                assert!(
                    !params[..i].contains(param),
                    "{name} declares `{param}` twice"
                );
            }
        }
    }

    /// Every [`CONSTRUCTORS`] entry names a class this crate registers, and
    /// one that declares slots. The helper builds an instance against that
    /// class's own layout ([`crate::instance::build`]), so a name that is not
    /// in [`CLASSES`] would panic at the first `new`, and a slotless one has
    /// no descriptor at all.
    #[test]
    fn every_constructible_class_is_registered_with_slots() {
        for (name, new) in CONSTRUCTORS {
            let found = class(name).unwrap_or_else(|| panic!("`{name}` is not a registered class"));
            assert!(
                !found.slots.is_empty(),
                "`{name}` is constructible but declares no slots"
            );
            let symbol = new.symbol;
            assert!(
                found.members().all(|member| member.symbol != symbol),
                "`{name}`'s constructor symbol `{symbol}` is also a member's"
            );
            // The seeded signature is looked up under this name, and a `new`
            // is the only thing that reaches it — a row spelled anything else
            // would be a member no call site can write.
            assert_eq!(
                new.name, "constructor",
                "`{name}`'s constructor row is spelled `{}`",
                new.name
            );
        }
    }

    /// No class is registered twice — [`class`] returns the first match, so a
    /// duplicate would silently hide every member on the second entry.
    #[test]
    fn no_class_is_registered_twice() {
        let mut names: Vec<&str> = CLASSES.iter().map(|class| class.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    /// No member declares more defaults than it has positional parameters —
    /// [`CoreMethod::defaults`] is aligned to the end of
    /// [`CoreMethod::positional`], so a longer slice has nowhere to align to
    /// and would make the required count underflow.
    #[test]
    fn no_member_declares_more_defaults_than_parameters() {
        for class in CLASSES {
            for method in class.members() {
                assert!(
                    method.defaults.len() <= method.positional().len(),
                    "{}::{} declares {} defaults for {} positional parameters",
                    class.name,
                    method.name,
                    method.defaults.len(),
                    method.positional().len()
                );
            }
        }
    }

    /// `rule:core-api/shape-rules` R2, mechanically: at most one options bag per member, always
    /// last, never empty, and never nested inside another type. Every one of
    /// those is load-bearing — [`CoreMethod::options`] reads only the last
    /// parameter, and `nvs_types::core_lib` synthesizes exactly one
    /// `ConstArg::Options` entry from it.
    #[test]
    fn an_options_bag_is_last_and_never_empty() {
        for class in CLASSES {
            for method in class.members() {
                for (index, param) in method.params.iter().enumerate() {
                    let CoreTy::Options(options) = param else {
                        continue;
                    };
                    assert_eq!(
                        index,
                        method.params.len() - 1,
                        "{}::{} puts its options bag at {index} of {} parameters",
                        class.name,
                        method.name,
                        method.params.len()
                    );
                    assert!(
                        !options.is_empty(),
                        "{}::{} declares an empty options bag",
                        class.name,
                        method.name
                    );
                    for option in *options {
                        assert!(
                            option.name.starts_with(|c: char| c.is_ascii_lowercase()),
                            "{}::{}'s option `{}` is not camelCase",
                            class.name,
                            method.name,
                            option.name
                        );
                        assert!(
                            !matches!(option.ty, CoreTy::Options(_)),
                            "{}::{}'s option `{}` nests a second bag",
                            class.name,
                            method.name,
                            option.name
                        );
                    }
                }
            }
        }
    }

    /// [`CoreTy::Variadic`], mechanically: at most one per member, always the
    /// last parameter, never beside an options bag, and never nested inside
    /// another type. Every one of those is load-bearing — [`CoreMethod::variadic`]
    /// reads only the last parameter, and `nvs_ir::lower::lower_call_args`
    /// collects exactly one trailing array from it.
    #[test]
    fn a_variadic_tail_is_last_and_alone() {
        fn nests_one(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Variadic(_) => true,
                CoreTy::Array(elem) | CoreTy::Nullable(elem) | CoreTy::Iterated(elem) => {
                    nests_one(elem)
                }
                CoreTy::Union(members) => members.iter().any(nests_one),
                CoreTy::Options(options) => options.iter().any(|option| nests_one(&option.ty)),
                _ => false,
            }
        }
        for class in CLASSES {
            for method in class.members() {
                assert!(
                    !nests_one(&method.return_ty),
                    "{}::{} returns a variadic, which is a parameter shape",
                    class.name,
                    method.name
                );
                for (index, param) in method.params.iter().enumerate() {
                    if let CoreTy::Variadic(elem) = param {
                        assert_eq!(
                            index,
                            method.params.len() - 1,
                            "{}::{} puts its variadic tail at {index} of {} parameters",
                            class.name,
                            method.name,
                            method.params.len()
                        );
                        assert!(
                            !nests_one(elem),
                            "{}::{} nests a variadic inside its variadic",
                            class.name,
                            method.name
                        );
                        continue;
                    }
                    assert!(
                        !nests_one(param),
                        "{}::{} nests a variadic inside parameter {index}",
                        class.name,
                        method.name
                    );
                }
                assert!(
                    method.variadic().is_none() || method.options().is_none(),
                    "{}::{} declares both a variadic tail and an options bag, which no call \
                     site could tell apart",
                    class.name,
                    method.name
                );
            }
        }
    }

    /// [`CoreMethod::written`] is the one place a call site's `<...>` order
    /// comes from, so the traversal it does — parameters left to right, then
    /// the return type, a repeat counted once — is held here rather than
    /// re-derived by a reader.
    #[test]
    fn a_written_type_parameter_is_ordered_and_deduplicated() {
        /// The fixture's reference card — `rule:core-api/reference-card`, so that no row anywhere in
        /// the crate is left undocumented.
        const SAMPLE_DOC: MethodDoc = MethodDoc {
            short: "A fixture rather than a member: the row this test reads its `<K, V, R>` \
                    order from.",
            params: &[
                ParamDoc {
                    name: "a",
                    desc: "An array whose element type is the written `K`.",
                    shape: &[],
                },
                ParamDoc {
                    name: "key",
                    desc: "One `K`, written at the call site.",
                    shape: &[],
                },
                ParamDoc {
                    name: "spare",
                    desc: "An optional `?V`, `null` by default.",
                    shape: &[],
                },
            ],
            ret: "The written `R`.",
            errors: &[],
        };
        const METHOD: CoreMethod = CoreMethod {
            name: "sample",
            names: &["a", "key"],
            params: &[
                CoreTy::Array(&CoreTy::Written("K")),
                CoreTy::Written("K"),
                CoreTy::Options(&[CoreOption {
                    name: "spare",
                    ty: CoreTy::Nullable(&CoreTy::Written("V")),
                    default: Const::Null,
                }]),
            ],
            defaults: &[],
            return_ty: CoreTy::Written("R"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_sample",
            doc: Some(&SAMPLE_DOC),
        };
        assert_eq!(METHOD.written(), vec!["K", "V", "R"]);
    }

    /// One variable, one binding site. A name declared both
    /// [`CoreTy::Written`] and [`CoreTy::Var`] in the same member would have
    /// the call site and the arguments each claiming it, and
    /// `nvs_types::generics`' "first binding wins" rule would settle that by
    /// accident rather than by decision.
    #[test]
    fn a_variable_is_written_or_inferred_but_never_both() {
        fn inferred(ty: &CoreTy, found: &mut Vec<&'static str>) {
            match ty {
                CoreTy::Var(name) | CoreTy::Bounded(name, _) | CoreTy::ShapeOfCallables(name) => {
                    found.push(name);
                }
                CoreTy::Array(inner)
                | CoreTy::Nullable(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Iterated(inner)
                | CoreTy::StringHoles(inner, _)
                | CoreTy::PropertyPath(inner) => {
                    inferred(inner, found);
                }
                CoreTy::Union(members) | CoreTy::InstanceAt(_, members) => {
                    members.iter().for_each(|m| inferred(m, found));
                }
                CoreTy::CallableSig(params, ret) => {
                    params.iter().for_each(|p| inferred(p, found));
                    inferred(ret, found);
                }
                CoreTy::Options(options) => {
                    options.iter().for_each(|o| inferred(&o.ty, found));
                }
                _ => {}
            }
        }
        for class in CLASSES {
            for method in class.members() {
                let mut names = Vec::new();
                method.params.iter().for_each(|p| inferred(p, &mut names));
                inferred(&method.return_ty, &mut names);
                for written in method.written() {
                    assert!(
                        !names.contains(&written),
                        "{}::{} declares `{written}` both written and inferred",
                        class.name,
                        method.name
                    );
                }
            }
        }
    }

    /// `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`'s
    /// pairing, over an options bag — the same rule
    /// [`a_nullable_shape_field_omits_as_the_never_written_marker`] holds one
    /// level down, and `rule:core-api/one-checked-shape-type` is why one rule
    /// covers both spellings. A bag flattens to one ABI argument per option
    /// and the [`Const`] an omitted one passes has no union-shaped spelling,
    /// so an option admitting `null` states its omission with
    /// [`Const::NeverWritten`] and one admitting none states it with
    /// [`Const::Null`] or a literal. Getting that pairing wrong is what would
    /// make an omitted option and a written `null` the same argument.
    #[test]
    fn a_nullable_option_omits_as_the_never_written_marker() {
        for class in CLASSES {
            for method in class.members() {
                for member in method.options().unwrap_or(&[]) {
                    assert_eq!(
                        admits_null(&member.ty),
                        matches!(member.default, Const::NeverWritten),
                        "{}::{}'s option `{}` pairs a `{}` type with a `{:?}` default, so an \
                         omitted option and a written one would reach the helper as the same \
                         argument",
                        class.name,
                        method.name,
                        member.name,
                        if admits_null(&member.ty) {
                            "nullable"
                        } else {
                            "non-nullable"
                        },
                        member.default
                    );
                }
            }
        }
    }

    /// A [`CoreTy::Shape`] flattens into one ABI argument per field of its
    /// merged arms, so it only means anything as a *whole parameter*: nested
    /// in an array, a union, an option or another shape's field there would be
    /// nothing for it to flatten into — `rule:core-api/shape-parameter`, the restriction
    /// `a_shape_of_callables_is_only_ever_a_whole_parameter` already holds
    /// for [`CoreTy::ShapeOfCallables`]. The emptiness half rides along here because
    /// it is the same walk: a shape with no arms, or an arm with no fields,
    /// accepts nothing a call site could write.
    #[test]
    fn a_shape_is_only_ever_a_whole_parameter() {
        fn nests_one(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Shape(_) => true,
                CoreTy::Array(elem)
                | CoreTy::Nullable(elem)
                | CoreTy::Keys(_, elem)
                | CoreTy::Variadic(elem)
                | CoreTy::Iterated(elem) => nests_one(elem),
                CoreTy::Union(members) => members.iter().any(nests_one),
                CoreTy::Options(options) => options.iter().any(|option| nests_one(&option.ty)),
                _ => false,
            }
        }
        for class in CLASSES {
            for method in class.members() {
                assert!(
                    !nests_one(&method.return_ty),
                    "{}::{} returns a shape, which has no runtime representation to answer with",
                    class.name,
                    method.name
                );
                for param in method.params {
                    let CoreTy::Shape(arms) = param else {
                        assert!(
                            !nests_one(param),
                            "{}::{} nests a shape inside a parameter",
                            class.name,
                            method.name
                        );
                        continue;
                    };
                    assert!(
                        !arms.is_empty(),
                        "{}::{} declares a shape with no arms",
                        class.name,
                        method.name
                    );
                    for arm in *arms {
                        assert!(
                            !arm.is_empty(),
                            "{}::{} declares a shape arm with no fields",
                            class.name,
                            method.name
                        );
                        for field in *arm {
                            assert!(
                                !nests_one(&field.ty),
                                "{}::{}'s shape field `{}` is itself a shape",
                                class.name,
                                method.name,
                                field.name
                            );
                        }
                    }
                }
            }
        }
    }

    /// Every arm of a shape parameter requires a field. The checker tells a
    /// shape from an options bag by that alone (`nvs_types::ty::CoreShape`'s
    /// `is_options_bag`), and it reads an option's mark but not a shape
    /// field's, so a shape with no required field would have its marks read
    /// as a bag's.
    #[test]
    fn every_shape_arm_requires_a_field() {
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    let CoreTy::Shape(arms) = param else {
                        continue;
                    };
                    for arm in *arms {
                        assert!(
                            arm.iter().any(|field| field.default.is_none()),
                            "{}::{} declares a shape arm with no required field",
                            class.name,
                            method.name
                        );
                    }
                }
            }
        }
    }

    /// `rule:core-api/shape-arms-are-disjoint`: checking a written anonymous object is "exactly
    /// one arm accepts it", so two arms that could both accept one is a **registry** bug and
    /// is refused here rather than at a call site. A pair is proved disjoint
    /// either by a field name both declare whose declared types share no
    /// value, or by one arm requiring a key the other does not declare at all
    /// — an exact-key check refuses the extra key, which is the whole of why
    /// `Db\Settings` needs no declared discriminant.
    #[test]
    fn a_shapes_arms_are_pairwise_disjoint() {
        /// The values a type admits, as atoms, or `None` for a type that is
        /// not a closed set of them. `rule:types/single-value-types`'s enum-case types are what
        /// separate real arms, so this stays deliberately small: anything
        /// wider is simply not a proof, and the pair must be separated by a
        /// required key instead.
        fn atoms(ty: &CoreTy) -> Option<Vec<String>> {
            match ty {
                CoreTy::EnumCase(name, case) => Some(vec![format!("{name}::{case}")]),
                CoreTy::SingleValueInt(value) => Some(vec![format!("int {value}")]),
                CoreTy::Union(members) => {
                    let mut all = Vec::new();
                    for member in *members {
                        all.extend(atoms(member)?);
                    }
                    Some(all)
                }
                _ => None,
            }
        }
        fn types_are_disjoint(left: &CoreTy, right: &CoreTy) -> bool {
            match (atoms(left), atoms(right)) {
                (Some(left), Some(right)) => !left.iter().any(|one| right.contains(one)),
                _ => false,
            }
        }
        fn requires_a_key_the_other_lacks(arm: &[CoreField], other: &[CoreField]) -> bool {
            arm.iter().any(|field| {
                field.default.is_none() && !other.iter().any(|one| one.name == field.name)
            })
        }
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    let CoreTy::Shape(arms) = param else {
                        continue;
                    };
                    for (index, arm) in arms.iter().enumerate() {
                        for other in &arms[index + 1..] {
                            let separated = arm.iter().any(|field| {
                                other
                                    .iter()
                                    .filter(|one| one.name == field.name)
                                    .any(|one| types_are_disjoint(&field.ty, &one.ty))
                            }) || requires_a_key_the_other_lacks(arm, other)
                                || requires_a_key_the_other_lacks(other, arm);
                            assert!(
                                separated,
                                "{}::{}'s shape arms {index} and a later one are not provably \
                                 disjoint, so an anonymous object could be accepted by both \
                                 and arm selection would have to guess",
                                class.name, method.name
                            );
                        }
                    }
                }
            }
        }
    }

    /// `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`'s
    /// pairing, over a shape's arms: every slot the written anonymous object does not
    /// fill passes a [`Const`], so "filled" is only readable while the
    /// constant an unfilled slot passes is one the field's own type cannot
    /// also hold. A field admitting `null` — a [`CoreTy::Nullable`], a
    /// [`CoreTy::Union`] with a null arm, or [`CoreTy::Mixed`], which admits
    /// one without spelling it — is therefore admitted exactly where its
    /// default is [`Const::NeverWritten`], and a field admitting none is
    /// admitted exactly where its default is anything else.
    #[test]
    fn a_nullable_shape_field_omits_as_the_never_written_marker() {
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    let CoreTy::Shape(arms) = param else {
                        continue;
                    };
                    for arm in *arms {
                        for field in *arm {
                            let Some(default) = field.default else {
                                // Required: no call site omits it, so there is
                                // no constant to pair with anything.
                                continue;
                            };
                            assert_eq!(
                                admits_null(&field.ty),
                                matches!(default, Const::NeverWritten),
                                "{}::{}'s shape field `{}` pairs a `{}` type with a `{default:?}` \
                                 default, so an omitted field and a written one would reach the \
                                 helper as the same argument",
                                class.name,
                                method.name,
                                field.name,
                                if admits_null(&field.ty) {
                                    "nullable"
                                } else {
                                    "non-nullable"
                                }
                            );
                        }
                    }
                }
            }
        }
    }

    /// The tag the slot an omitting call site fills carries, or `None` where
    /// the default is a **literal** of the option's own type.
    ///
    /// The two guards above hold which [`Const`] a row declares; this is the
    /// value half of the same question, because a helper branches on a tag
    /// rather than on a registry constant. It goes through
    /// `nvs_runtime::Value`'s own constructors rather than naming a tag, so a
    /// runtime that moved either one moves this with it. A literal states no
    /// third state at all — it is a value a call site could equally have
    /// written — which is why there is nothing here to hold about one.
    fn omitted_tag(default: Const) -> Option<nvs_runtime::Tag> {
        match default {
            Const::NeverWritten => nvs_runtime::Value::unset().tag(),
            Const::Null => nvs_runtime::Value::null().tag(),
            _ => None,
        }
    }

    /// `rule:core-api/the-bag-abi-is-unchanged`'s one moving part, read off
    /// every registered row: which constant fills an omitted slot. A nullable
    /// option or shape field fills it with the never-written marker, whose tag
    /// no value the type system can spell carries
    /// (`rule:core-api/the-marker-never-reaches-a-program`); everything else
    /// fills it with a null or a literal, and lowers exactly as it did before
    /// the distinction existed.
    ///
    /// The count at the end is what keeps this from passing vacuously the day
    /// the rows stop spending the distinction: `Core\Uri::with`'s three
    /// removable components are the floor
    /// (`rule:core-classes/uri-removable-components`).
    #[test]
    fn a_nullable_option_omits_as_unset_and_a_non_nullable_one_omits_as_null() {
        let marker = nvs_runtime::Value::unset().tag();
        let mut nullable = 0;
        // One walk over both spellings of the same checked type
        // (`rule:core-api/one-checked-shape-type`), so an option and a shape
        // field cannot come to fill a slot differently.
        for class in CLASSES {
            for method in class.members() {
                let options = method.options().unwrap_or(&[]);
                let fields = method.params.iter().flat_map(|param| match param {
                    CoreTy::Shape(arms) => arms.iter().flat_map(|arm| arm.iter()).collect(),
                    _ => Vec::new(),
                });
                let declared = options
                    .iter()
                    .map(|option| (option.name, &option.ty, Some(option.default)))
                    .chain(fields.map(|field| (field.name, &field.ty, field.default)));
                for (name, ty, default) in declared {
                    // Required: no call site omits it, so no constant fills
                    // anything.
                    let Some(default) = default else {
                        continue;
                    };
                    if admits_null(ty) {
                        nullable += 1;
                        assert_eq!(
                            omitted_tag(default),
                            marker,
                            "{}::{}'s `{name}` admits `null`, so an omission that arrived as one \
                             would be the argument a written `null` already is",
                            class.name,
                            method.name
                        );
                    } else {
                        assert_ne!(
                            omitted_tag(default),
                            marker,
                            "{}::{}'s `{name}` has no `null` for the marker to be told apart \
                             from, so it would be a third state no helper can read",
                            class.name,
                            method.name
                        );
                    }
                }
            }
        }
        assert!(
            nullable >= 3,
            "only {nullable} registered field(s) spend the omitted-versus-null distinction, \
             which is fewer than `Core\\Uri::with`'s three removable components"
        );
    }

    /// Why the checker's refusal is load-bearing rather than a courtesy: a
    /// non-nullable option's *omission* already arrives under `Tag::Null`, so
    /// a written `null` that got past the checker would be the very argument
    /// the helper reads as **not given**. There is no run-time state left for
    /// one to occupy, and no member can grow a removal for a component whose
    /// row does not admit one.
    /// `tests/conformance/reject/a-uri-component-with-no-removal-refuses-a-written-null.nvst`
    /// pins that refusal from the language side; this holds the rows it rests
    /// on.
    ///
    /// `Core\Uri::with` is named directly at the end because
    /// `rule:core-classes/uri-removable-components` splits its six components
    /// three and three on exactly this question — a fourth removal, or a lost
    /// one, is a rule change rather than a row edit.
    #[test]
    fn a_null_written_into_a_non_nullable_option_is_still_refused() {
        let written_null = nvs_runtime::Value::null().tag();
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    if admits_null(&option.ty) {
                        continue;
                    }
                    assert!(
                        omitted_tag(option.default).is_none()
                            || omitted_tag(option.default) == written_null,
                        "{}::{}'s option `{}` omits as {:?}, which is neither the null a written \
                         one would be nor a literal of its own type",
                        class.name,
                        method.name,
                        option.name,
                        option.default
                    );
                }
            }
        }

        let with = crate::uri::CLASS
            .members()
            .find(|method| method.name == "with")
            .expect("`Core\\Uri::with` is registered");
        let removable: Vec<&str> = with
            .options()
            .expect("`with` takes one options bag and nothing else")
            .iter()
            .filter(|option| admits_null(&option.ty))
            .map(|option| option.name)
            .collect();
        assert_eq!(removable, ["port", "query", "fragment"]);
    }

    /// Whether a declared type admits a written `null` — the left-hand column
    /// of `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`'s
    /// pairing, shared by the two guards that hold it so an option and a shape
    /// field cannot come to answer it differently.
    fn admits_null(ty: &CoreTy) -> bool {
        match ty {
            CoreTy::Nullable(_) | CoreTy::Mixed => true,
            CoreTy::Union(members) => members.iter().any(admits_null),
            _ => false,
        }
    }

    /// The members that still owe `rule:security/unclassified-parameter-refuses-tainted` a classification, frozen at the
    /// size the gate below landed at.
    ///
    /// **Only deletions.** A member reaches this list once, when the gate is
    /// written, and leaves it when its parameters are classified;
    /// `every_member_parameter_carries_a_qualifier_classification` fails on a
    /// member that is here *and* classified, so an entry cannot go stale and a
    /// new member cannot be added to it.
    const UNCLASSIFIED: &[(&str, &str)] = &[("Core\\Csv", "format")];

    /// `rule:security/unclassified-parameter-refuses-tainted`: every `string`/`bytes` parameter of a `Core` member
    /// carries a qualifier classification, and a member that ships without one
    /// fails this crate's own suite rather than merely a review. The default an
    /// unclassified parameter gets is *refusal*, so a forgotten mark costs a
    /// program a call it should have been able to make — never a security
    /// event, which is the whole of that section.
    ///
    /// **A ratchet, in both directions**, exactly as
    /// `every_core_class_has_a_conformance_floor_of_three` is: an unclassified
    /// member missing from [`UNCLASSIFIED`] fails, and a classified member
    /// still named in it fails too. The list only shrinks.
    ///
    /// **What counts as a `string`/`bytes` parameter**: the parameter's own
    /// type, and the same type under [`CoreTy::Nullable`],
    /// [`CoreTy::Variadic`], [`CoreTy::Union`], or as one option of a
    /// [`CoreTy::Options`] bag — every position where the *argument* the call
    /// writes is itself a string. Under [`CoreTy::Array`] or
    /// [`CoreTy::Iterated`] the argument is a container and the string is its
    /// element type, so an unclassified element is not owed a mark here: it
    /// refuses a tainted entry, and a row that admits one writes the element
    /// contagious, laundered or neutral, as `Core\Str::join`,
    /// `Core\Html::attributes` and `Core\Mail::send` do
    /// ([`CoreTy::classification`]).
    #[test]
    fn every_member_parameter_carries_a_qualifier_classification() {
        fn unclassified(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Nullable(inner) | CoreTy::Variadic(inner) => unclassified(inner),
                CoreTy::Union(members) => members.iter().any(unclassified),
                CoreTy::Options(options) => options.iter().any(|option| unclassified(&option.ty)),
                other => other.is_unclassified_string(),
            }
        }

        let mut owing = Vec::new();
        for class in CLASSES {
            for method in class.members() {
                if method.params.iter().any(unclassified) {
                    owing.push((class.name, method.name));
                }
            }
        }

        let listed = |class: &str, member: &str| {
            UNCLASSIFIED
                .iter()
                .any(|(one, other)| *one == class && *other == member)
        };
        let missing = owing
            .iter()
            .filter(|(class, member)| !listed(class, member))
            .map(|(class, member)| format!("        ({class:?}, {member:?}),"))
            .collect::<Vec<_>>();
        assert!(
            missing.is_empty(),
            "{} member(s) have an unclassified `string`/`bytes` parameter and are not named in \
             UNCLASSIFIED. Classify them -- `CoreTy::Text(Qual::…)` / `CoreTy::Blob(Qual::…)` in \
             the row -- or, if this gate is being re-frozen, these are the lines:\n{}",
            missing.len(),
            missing.join("\n")
        );

        for (class, member) in UNCLASSIFIED {
            assert!(
                owing
                    .iter()
                    .any(|(one, other)| one == class && other == member),
                "{class}::{member} carries its classification and is still named in \
                 UNCLASSIFIED; delete that line, because the list only shrinks"
            );
        }
    }

    /// A union parameter answers the mark its arms declare, both halves:
    /// `Core\Regex`'s `Pattern|string` positions are
    /// `rule:security/regex-pattern-is-a-sink`'s sink because their text arm
    /// says so, and a union that declares nothing usable answers `None`, which
    /// refuses.
    ///
    /// The table asks the second half where the registry has no row to ask it
    /// of: a disagreement between two arms, and an arm that could carry a mark
    /// and does not.
    #[test]
    fn a_union_parameter_carries_the_classification_its_arms_declare() {
        let mut positions = 0;
        for method in crate::regex::CLASS.members() {
            for param in method.params {
                if matches!(param, CoreTy::Union(_)) {
                    positions += 1;
                    assert_eq!(
                        param.classification(),
                        Some(Qual::Sink),
                        "`Core\\Regex::{}`'s `Pattern|string` no longer reads as a sink, so its \
                         refusal of a tainted pattern is back to being the default",
                        method.name
                    );
                }
            }
        }
        assert!(
            positions >= 6,
            "{positions} `Pattern|string` position(s) found, and the rows that take one are the \
             reason this reads a mark out of a union at all"
        );

        const KEY: &[CoreTy] = &[CoreTy::Int, CoreTy::Str];
        const NEUTRAL_KEY: &[CoreTy] = &[CoreTy::Int, CoreTy::Text(Qual::Neutral)];
        const DATA: &[CoreTy] = &[
            CoreTy::Blob(Qual::Contagious),
            CoreTy::Text(Qual::Contagious),
        ];
        const DISAGREEING: &[CoreTy] = &[CoreTy::Blob(Qual::Sink), CoreTy::Text(Qual::Neutral)];

        assert_eq!(
            CoreTy::Union(KEY).classification(),
            None,
            "an `int|string` whose text arm is the unclassified spelling declares nothing"
        );
        assert_eq!(
            CoreTy::Union(NEUTRAL_KEY).classification(),
            Some(Qual::Neutral),
            "one arm carries the mark and the `int` beside it was never a qualifier question"
        );
        assert_eq!(
            CoreTy::Union(DATA).classification(),
            Some(Qual::Contagious),
            "two arms agreeing are the mark, not a disagreement"
        );
        assert_eq!(
            CoreTy::Union(DISAGREEING).classification(),
            None,
            "two arms disagreeing answer the refusing default rather than either one"
        );
    }

    /// An `array<…>` parameter answers its element's mark for the three marks
    /// whose admission is sound, a union element included, and `None` for a
    /// sink element. `Core\Process::run`'s argument list is the row that needs
    /// the last half: its words are a command's, so a tainted one refuses.
    #[test]
    fn an_array_parameter_carries_the_mark_its_element_declares() {
        const NEUTRAL_UNION: &[CoreTy] = &[CoreTy::Text(Qual::Neutral), CoreTy::Int];
        const MARKED: [(CoreTy, Qual); 3] = [
            (CoreTy::Text(Qual::Contagious), Qual::Contagious),
            (CoreTy::Text(Qual::Launder), Qual::Launder),
            (CoreTy::Text(Qual::Neutral), Qual::Neutral),
        ];
        for (elem, mark) in &MARKED {
            assert_eq!(
                CoreTy::Array(elem).classification(),
                Some(*mark),
                "an element marked {mark:?} admits what the same scalar parameter admits"
            );
        }
        assert_eq!(
            CoreTy::Array(&CoreTy::Union(NEUTRAL_UNION)).classification(),
            Some(Qual::Neutral),
            "a union element takes the mark of its text arm"
        );
        assert_eq!(
            CoreTy::Array(&CoreTy::Text(Qual::Sink)).classification(),
            None,
            "a sink element refuses a tainted entry"
        );
        for method in crate::process::CLASS.members() {
            if matches!(method.name, "run" | "spawn") {
                assert_eq!(
                    method.params[1].classification(),
                    None,
                    "`Core\\Process::{}`'s argument list admits a tainted word",
                    method.name
                );
            }
        }
    }

    /// [`implements_parses`] at the one class that satisfies it, and at every
    /// class carrying neither half of the pair — the ordinary bound beside
    /// [`the_parses_roster_is_the_classes_carrying_the_whole_pair`]'s two near
    /// misses, which are the classes carrying half of it.
    #[test]
    fn implements_parses_is_true_for_core_uuid_and_false_for_a_class_without_both_members() {
        assert!(implements_parses(crate::uuid::NAME));

        // Swept rather than named, because which class carries neither member
        // is the roster's business and changes without this question changing:
        // a class with no `parse` and no `tryParse` has nothing for either name
        // comparison to find, whatever else it declares.
        for class in CLASSES {
            let half = class
                .methods
                .iter()
                .any(|member| member.name == "parse" || member.name == "tryParse");
            assert!(
                half || !implements_parses(class.name),
                "`{}` carries neither half of the pair and is not an implementor",
                class.name
            );
        }

        // A name the roster does not carry answers `false` rather than
        // panicking. The predicate is asked by a binding site about whatever
        // type a parameter declared, which is most often a user's class and not
        // a `Core` one at all — that answer comes from the other table
        // (`nvs_types::commands`' `reaches_parses`), and this one has to hand it
        // over rather than assume the name is its own.
        assert!(!implements_parses(r"App\Models\Slug"));
        assert!(!implements_parses("Parses"));
    }

    /// Every `Core` class a route or a command value can be typed at through `Parses` is bound
    /// by [`core_parse`], so no such value reaches the program's class table and misses.
    #[test]
    fn core_parse_binds_every_core_parses_class_the_readers_do_not_convert_themselves() {
        for class in CLASSES {
            if !implements_parses(class.name) || class.name == crate::uuid::NAME {
                continue;
            }
            let text = nvs_runtime::Value::text("not an id");
            let outcome = core_parse(class.name, text);
            #[expect(unsafe_code, reason = "this frame owns the one reference `text` holds")]
            drop(unsafe { nvs_runtime::OwnedValue::from_raw(text) });
            assert!(
                outcome.is_some(),
                "`{}` has no arm in `core_parse`",
                class.name
            );
        }
        assert!(core_parse(r"App\Models\Slug", nvs_runtime::Value::null()).is_none());
    }

    /// The half of the pair the interface is read through: `tryParse` **is**
    /// `parse` with the throw caught, so it reads that same one text and
    /// answers the nullable of its own class. A nullable over anything else is
    /// a different pair — asserted as the shape the rows carry rather than by
    /// restating [`implements_parses`]' own match arms.
    #[test]
    fn implements_parses_requires_try_parse_to_answer_the_nullable_self() {
        let uuid = CLASSES
            .iter()
            .find(|class| class.name == crate::uuid::NAME)
            .expect("`Core\\Uuid` is on the roster");
        let try_parse = uuid
            .methods
            .iter()
            .find(|member| member.name == "tryParse")
            .expect("the pair's second half");
        assert!(
            matches!(try_parse.params, [CoreTy::Text(Qual::Neutral)])
                && try_parse.defaults.is_empty(),
            "the same one text `parse` reads, with nothing beside it"
        );
        assert!(
            matches!(
                try_parse.return_ty,
                CoreTy::Nullable(CoreTy::Instance(answered)) if *answered == crate::uuid::NAME
            ),
            "the nullable of its own class, which is what makes it `parse` with the throw caught"
        );

        // The sweep one row cannot make: no class anywhere on the roster
        // carries a `tryParse` answering the nullable of *another* class, so
        // the predicate never has to choose between two readings of the pair,
        // and a member that grew one fails here before it reaches a binding
        // site.
        for class in CLASSES {
            for member in class.methods {
                assert!(
                    member.name != "tryParse"
                        || matches!(
                            member.return_ty,
                            CoreTy::Nullable(CoreTy::Instance(answered))
                                if *answered == class.name
                        ),
                    "`{}::tryParse` answers something other than the nullable of its own class",
                    class.name
                );
            }
        }
    }

    /// [`implements_parses`]' answer over the whole roster rather than at the
    /// one class that satisfies it. A member grown beside the pair, a `parse`
    /// reclassified, or a `tryParse` whose nullable stops naming its own class
    /// changes this list before it changes a binding site — which is the only
    /// place the interface is asked for.
    #[test]
    fn the_parses_roster_is_the_classes_carrying_the_whole_pair() {
        let implementors = CLASSES
            .iter()
            .map(|class| class.name)
            .filter(|name| implements_parses(name))
            .collect::<Vec<_>>();
        assert_eq!(
            implementors,
            vec![crate::uuid::NAME, crate::queue::ID_NAME],
            "`Core\\Uuid` and `Core\\Queue\\Id` are the whole roster today"
        );

        assert!(
            !implements_parses(crate::uri::NAME),
            "`Core\\Uri::parse` is `Qual::Contagious` over an object result, so it refuses the \
             `tainted string` the interface declares. Widening it is a decision and not a typo: a \
             URI's components come back out as plain `string`s, so a `Neutral` parse there would \
             launder attacker text through `scheme()` and `path()`, which is not what a checked \
             conversion buys"
        );
        assert!(
            !implements_parses(crate::time::DURATION_NAME),
            "`Core\\Time\\Duration::parse` reads one `Qual::Neutral` text and answers its own \
             class, and carries no `tryParse` — half the pair is not the interface"
        );
    }

    /// A [`CoreTy::Nullable`] wraps something a `null` can actually widen a
    /// type of: never a second nullable, which the interner would collapse
    /// into the first, and never `void`, which is a return-position marker
    /// rather than a type a value can have.
    #[test]
    fn a_nullable_wraps_something_that_can_be_null() {
        fn check(ty: &CoreTy, what: &str) {
            match ty {
                CoreTy::Nullable(inner) => {
                    assert!(
                        !matches!(**inner, CoreTy::Nullable(_) | CoreTy::Void),
                        "{what} nests {inner:?} inside a nullable"
                    );
                    check(inner, what);
                }
                CoreTy::Array(elem) | CoreTy::Variadic(elem) | CoreTy::Iterated(elem) => {
                    check(elem, what);
                }
                CoreTy::Union(members) => {
                    for member in *members {
                        check(member, what);
                    }
                }
                CoreTy::Options(options) => {
                    for option in *options {
                        check(&option.ty, what);
                    }
                }
                _ => {}
            }
        }
        for class in CLASSES {
            for method in class.members() {
                let what = format!("{}::{}", class.name, method.name);
                check(&method.return_ty, &what);
                for param in method.params {
                    check(param, &what);
                }
            }
        }
    }

    /// [`CoreTy::ShapeOfCallables`] binds a variable its member's return type
    /// reads back, so it only means anything as a whole parameter: nested in
    /// an array, a union or an option it would name a variable nothing ever
    /// binds, and in return position it would name one at the moment it is
    /// meant to be read.
    #[test]
    fn a_shape_of_callables_is_only_ever_a_whole_parameter() {
        fn nests_one(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::ShapeOfCallables(_) => true,
                CoreTy::Array(elem)
                | CoreTy::Nullable(elem)
                | CoreTy::Keys(_, elem)
                | CoreTy::Variadic(elem)
                | CoreTy::Iterated(elem) => nests_one(elem),
                CoreTy::Union(members) => members.iter().any(nests_one),
                CoreTy::Options(options) => options.iter().any(|option| nests_one(&option.ty)),
                // A written signature is a type and may be nested anywhere,
                // but a shape of callables inside one is as meaningless as one
                // inside an array — the variable it names would be bound from
                // a position no argument occupies.
                CoreTy::CallableSig(params, ret) => params.iter().any(nests_one) || nests_one(ret),
                _ => false,
            }
        }
        for class in CLASSES {
            for method in class.members() {
                assert!(
                    !nests_one(&method.return_ty),
                    "{}::{} returns a shape of callables",
                    class.name,
                    method.name
                );
                for param in method.params {
                    if matches!(param, CoreTy::ShapeOfCallables(_)) {
                        continue;
                    }
                    assert!(
                        !nests_one(param),
                        "{}::{} nests a shape of callables inside a parameter",
                        class.name,
                        method.name
                    );
                }
            }
        }
    }

    /// The variable a [`CoreTy::ShapeOfCallables`] binds is one the member
    /// actually reads back — a row naming `S` in the callback and `V` in the
    /// result would type-check every call to `mixed` with nothing to say why.
    #[test]
    fn a_callback_result_variable_is_mentioned_by_the_return_type() {
        fn mentions(ty: &CoreTy, name: &str) -> bool {
            match ty {
                CoreTy::Var(var) => *var == name,
                CoreTy::Array(elem)
                | CoreTy::Nullable(elem)
                | CoreTy::Keys(_, elem)
                | CoreTy::Variadic(elem)
                | CoreTy::Iterated(elem)
                | CoreTy::StringHoles(elem, _)
                | CoreTy::PropertyPath(elem) => mentions(elem, name),
                CoreTy::Union(members) => members.iter().any(|member| mentions(member, name)),
                _ => false,
            }
        }
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    let CoreTy::ShapeOfCallables(name) = param else {
                        continue;
                    };
                    assert!(
                        mentions(&method.return_ty, name),
                        "{}::{} binds `{name}` from its callback but never returns it",
                        class.name,
                        method.name
                    );
                }
            }
        }
    }

    /// One row, and one only, names a callable parameter that is not a written
    /// signature. `rule:types/callable-signature` is why: a signature says what
    /// a callback answers at a position every layer downstream already
    /// understands, so a `Core`-only spelling has to earn itself.
    ///
    /// `Core\Task::all` earns it, because its answer is a *shape* of its
    /// fields' results rather than one callback's and no written signature
    /// spells that: `rule:concurrency/all-answers-a-typed-shape` wants the
    /// argument's own field names back, and the call site is what chooses
    /// them. Asserted as the whole list rather than row by row, so a second
    /// row reaching for it says so here instead of passing quietly.
    #[test]
    fn only_task_all_names_a_shape_of_callables() {
        let mut rows = Vec::new();
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    if matches!(param, CoreTy::ShapeOfCallables(_)) {
                        rows.push(format!("{}::{}", class.name, method.name));
                    }
                }
            }
        }
        assert_eq!(
            rows,
            [r"Core\Task::all"],
            "a callback's result is its written signature's return type, not a \
             variable named beside an opaque `callable`"
        );
    }

    /// `rule:types/callable-signature`'s whole point, swept: a callback a
    /// `Core` member *calls* says what it is handed and what it must answer,
    /// so a mismatch is refused where the call is written rather than by
    /// `nvs_runtime::call_callable`'s per-argument tag test one frame in. That
    /// check is `rule:security/isolate-shares-nothing`'s guard between a
    /// mismatched argument and an arbitrary dereference, and a proven call
    /// site stops paying it.
    ///
    /// Two kinds of row still write bare [`CoreTy::Callable`], and both are
    /// named here so a third cannot join by accident. A **reference to a
    /// declaration** is not a callback at all: nothing in `Core\Attributes`
    /// calls `$target`, it reads the attributes off whatever declaration the
    /// reference names, so there is no signature the member could state.
    /// `Core\Router`'s link members are references of the same kind: the link
    /// reads the route off the method and never calls it. An
    /// **option bag's field** is not a parameter and is not swept — `{by?:
    /// callable}` and its six siblings still stand at the top of the lattice,
    /// which is `rule:types/callable-signature`'s own allowance rather than an
    /// oversight, and they have had no pass of their own yet.
    #[test]
    fn every_callback_parameter_declares_its_signature() {
        /// Whether a *parameter* is, or wraps, a bare `callable`. An
        /// options bag is not descended into: its fields are not parameters,
        /// and R2 gives them their own rules.
        fn bare(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Callable => true,
                CoreTy::Array(inner)
                | CoreTy::Nullable(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Iterated(inner) => bare(inner),
                CoreTy::Union(members) => members.iter().any(bare),
                _ => false,
            }
        }
        let rows = CLASSES
            .iter()
            .flat_map(|class| {
                class
                    .members()
                    .map(move |method| (class.name, method.name, method.params))
            })
            .chain(
                CONSTRUCTORS
                    .iter()
                    .map(|(class, method)| (*class, method.name, method.params)),
            );
        let mut unspelled = Vec::new();
        for (class, member, params) in rows {
            if params.iter().any(bare) {
                unspelled.push(format!("{class}::{member}"));
            }
        }
        unspelled.sort_unstable();
        // `Core\Router`'s three link members and `Core\Router\Match::is` take
        // the method a route is declared on, which they never call.
        assert_eq!(
            unspelled,
            [
                r"Core\Attributes::all",
                r"Core\Attributes::get",
                r"Core\Router::url",
                r"Core\Router::urlAbsolute",
                r"Core\Router::urlSigned",
                r"Core\Router\Match::is",
            ],
            "a `Core` callback writes `CoreTy::CallableSig`; a bare `callable` \
             parameter is either a reference to a declaration or a row that \
             has not been given its signature yet"
        );
    }

    /// A union has at least two members — a one-member union is that member,
    /// and the interner collapses it, so writing one here would be a row that
    /// does not say what it looks like it says.
    #[test]
    fn a_union_has_at_least_two_members() {
        for class in CLASSES {
            for method in class.members() {
                for param in method.params {
                    if let CoreTy::Union(members) = param {
                        assert!(
                            members.len() >= 2,
                            "{}::{} declares a {}-member union",
                            class.name,
                            method.name,
                            members.len()
                        );
                    }
                }
            }
        }
    }

    /// The one member that has a bag today, spelled out — so a paste error
    /// that dropped `step` would fail here rather than only at
    /// `examples/core.nvs`.
    #[test]
    fn range_declares_one_step_option_defaulting_to_one() {
        let range = class(r"Core\Arr")
            .expect(r"Core\Arr is registered")
            .methods
            .iter()
            .find(|method| method.name == "range")
            .expect("range is registered");
        assert_eq!(range.positional().len(), 2);
        let options = range.options().expect("range takes an options bag");
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].name, "step");
        assert!(matches!(options[0].default, Const::Int(1)));
    }

    /// A `Core` enum's name and cases follow `rule:core-api/identifier-casing`'s casing rules too —
    /// `PascalCase` for both, since a case is a type-level name (that rule's
    /// enum-case row), not a member.
    #[test]
    fn every_core_enum_name_and_case_follows_the_casing_rules() {
        for declared in ENUMS {
            assert!(
                declared.name.starts_with(r"Core\"),
                "{} is not under Core",
                declared.name
            );
            assert!(!declared.cases.is_empty(), "{} has no cases", declared.name);
            for (case, _) in declared.cases {
                assert!(
                    case.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{}::{case} is not PascalCase",
                    declared.name
                );
            }
        }
    }

    /// Every [`Const::EnumCase`] default names an enum this crate registers
    /// and a case that enum actually has — the check that keeps a default and
    /// its case from drifting apart, since `nvs_types::core_lib` resolves one
    /// against the other and panics if it cannot.
    #[test]
    fn every_enum_case_default_names_a_real_case() {
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    let Const::EnumCase(name, case) = option.default else {
                        continue;
                    };
                    let declared = core_enum(name).unwrap_or_else(|| {
                        panic!(
                            "{}::{} defaults `{}` to an unregistered enum `{name}`",
                            class.name, method.name, option.name
                        )
                    });
                    assert!(
                        declared.cases.iter().any(|(found, _)| *found == case),
                        "{}::{} defaults `{}` to `{name}::{case}`, which is not a case",
                        class.name,
                        method.name,
                        option.name
                    );
                }
            }
        }
    }

    /// Every [`CaseDoc`] names a case its enum actually declares, in the
    /// enum's own order — the check that keeps an enum's card and its case
    /// table from drifting apart, since `nvs meta --json` emits the card by
    /// name and a consumer looks a case up by it.
    #[test]
    fn every_enum_case_doc_names_a_real_case() {
        nvs_footprint::every_card();
        for declared in ENUMS {
            let Some(doc) = declared.doc else {
                continue;
            };
            let documented: Vec<&str> = doc.cases.iter().map(|case| case.name).collect();
            let cases: Vec<&str> = declared
                .cases
                .iter()
                .map(|(name, _)| *name)
                .filter(|name| documented.contains(name))
                .collect();
            for case in &documented {
                assert!(
                    cases.contains(case),
                    "{}'s card documents `{case}`, which is not a case",
                    declared.name
                );
            }
            assert_eq!(
                documented, cases,
                "{}'s card lists its cases out of declaration order",
                declared.name
            );
        }
    }

    /// `rule:core-api/shape-rules` R2's names, structurally: one per positional slot, in that
    /// order, `camelCase`, distinct within a row, and never the bag's own
    /// [`OPTIONS_NAME`] — which is not on the row at all.
    ///
    /// The alignment is what every consumer relies on, because a name resolves
    /// to a slot by its *index* here: `nvs_types::core_lib` reads
    /// [`CoreMethod::names`] the way it reads [`CoreMethod::positional`], and
    /// the two lists disagreeing would bind an argument to the wrong
    /// parameter rather than reject it.
    #[test]
    fn every_registry_row_names_one_parameter_per_positional_slot() {
        for class in CLASSES {
            for method in class.members() {
                assert_eq!(
                    method.names.len(),
                    method.positional().len(),
                    "{}::{} names {:?} for {} positional parameter(s)",
                    class.name,
                    method.name,
                    method.names,
                    method.positional().len()
                );
                for name in method.names {
                    assert!(
                        name.starts_with(|c: char| c.is_ascii_lowercase())
                            && name.chars().all(|c| c.is_ascii_alphanumeric()),
                        "{}::{}'s parameter `{name}` is not camelCase",
                        class.name,
                        method.name
                    );
                    assert_ne!(
                        *name, OPTIONS_NAME,
                        "{}::{} gives a positional parameter the trailing bag's own name",
                        class.name, method.name
                    );
                }
                let distinct: BTreeSet<&str> = method.names.iter().copied().collect();
                assert_eq!(
                    distinct.len(),
                    method.names.len(),
                    "{}::{} names two parameters the same: {:?}",
                    class.name,
                    method.name,
                    method.names
                );
            }
        }
    }

    /// [`CoreTy::Entry`] is checked at one call path only —
    /// `nvs_types::expr::calls`'s `infer_static_call`, where an argument's
    /// *written shape* is still visible — so the mark on an **instance** row
    /// would be a parameter that quietly accepts the `callable` `rule:security/isolate-shares-nothing`
    /// refuses. Nothing in the checker can see that mistake, and this roster
    /// can: the mark is legal on a static row and nowhere else.
    ///
    /// The second assertion is that some row still writes it. The rule's whole
    /// mechanism — the variant, `entry_parameter`, the hook — is reachable only
    /// through a marked row, so a registry that stopped marking one would leave
    /// every piece of it compiling and testing green while checking nothing.
    #[test]
    fn an_entry_parameter_is_declared_only_on_a_static_row() {
        let mut marked = 0_usize;
        for class in CLASSES {
            for method in class.instance {
                assert!(
                    !method.params.iter().any(|ty| matches!(ty, CoreTy::Entry)),
                    "{}::{} marks an isolate entry on an instance row, where the \
                     checker's rule never runs",
                    class.name,
                    method.name
                );
            }
            for method in class.methods {
                marked += method
                    .params
                    .iter()
                    .filter(|ty| matches!(ty, CoreTy::Entry))
                    .count();
            }
        }
        assert!(
            marked > 0,
            "`rule:concurrency/an-upgrade-is-spawn-shaped`'s `Core\\Socket::upgrade` declares one"
        );
    }

    /// Every member on [`CALL_SITE_MEMBERS`] is a registered row whose argument
    /// list has a fixed length, which is what makes the call site's constant
    /// readable as the **last** slot.
    ///
    /// A variadic member's own tail is its last slot and its position is what
    /// the site constant would take, so the two cannot share a member: that is
    /// [`SOURCE_MEMBERS`]' whole reason for claiming argument 0 instead, and
    /// this is the check that keeps the cheaper choice honest here.
    #[test]
    fn every_call_site_member_takes_a_fixed_argument_list() {
        for (owner, name) in CALL_SITE_MEMBERS {
            let class = self::class(owner).unwrap_or_else(|| {
                panic!("`{owner}` takes a call site and is not a registered class");
            });
            let member = class
                .members()
                .find(|member| member.name == *name)
                .unwrap_or_else(|| panic!("`{owner}::{name}` takes a call site and is no row"));
            assert!(
                member.variadic().is_none(),
                "`{owner}::{name}` is variadic, so its last argument is its own tail"
            );
        }
    }

    /// Every [`QUERY_SITE_MEMBERS`] name is a fixed-length row on every
    /// [`QUERY_SITE_OWNERS`] class that registers rows, and none is on
    /// [`CALL_SITE_MEMBERS`], so the site id is the last slot alone.
    #[test]
    fn every_query_site_member_takes_a_fixed_argument_list() {
        for owner in [crate::db::CONNECTION_NAME, crate::db::TRANSACTION_NAME] {
            let class = self::class(owner)
                .unwrap_or_else(|| panic!("`{owner}` takes a query site and is no class"));
            for name in QUERY_SITE_MEMBERS {
                let member = class
                    .members()
                    .find(|member| member.name == *name)
                    .unwrap_or_else(|| {
                        panic!("`{owner}::{name}` takes a query site and is no row")
                    });
                assert!(
                    member.variadic().is_none(),
                    "`{owner}::{name}` is variadic, so its last argument is its own tail"
                );
                assert!(
                    !takes_call_site(owner, name),
                    "`{owner}::{name}` is on two rosters that each claim the last slot"
                );
            }
        }
    }

    /// Every [`RECORDED_SITE_MEMBERS`] entry is a registered fixed-length row that is on no
    /// other roster claiming the last slot, so the site id the compiler appends is that slot.
    #[test]
    fn every_recorded_site_member_takes_a_fixed_argument_list() {
        for (owner, name) in RECORDED_SITE_MEMBERS {
            let class = self::class(owner)
                .unwrap_or_else(|| panic!("`{owner}` records a site and is no class"));
            let member = class
                .members()
                .find(|member| member.name == *name)
                .unwrap_or_else(|| panic!("`{owner}::{name}` records a site and is no row"));
            assert!(
                member.variadic().is_none(),
                "`{owner}::{name}` is variadic, so its last argument is its own tail"
            );
            assert!(
                !takes_call_site(owner, name) && !takes_query_site(owner, name),
                "`{owner}::{name}` is on two rosters that each claim the last slot"
            );
        }
    }

    /// Every member on [`MUST_USE_MEMBERS`] is a registered row with a result
    /// to use: a `void` member's call is a statement and nothing else, so a
    /// row for one would refuse every call to it.
    #[test]
    fn every_must_use_member_is_a_registered_row_with_a_result() {
        for (owner, name, help) in MUST_USE_MEMBERS {
            let class = self::class(owner).unwrap_or_else(|| {
                panic!("`{owner}` is on the must-use roster and is not a registered class");
            });
            let member = class
                .members()
                .find(|member| member.name == *name)
                .unwrap_or_else(|| {
                    panic!("`{owner}::{name}` is on the must-use roster and is no row")
                });
            assert!(
                !matches!(member.return_ty, CoreTy::Void),
                "`{owner}::{name}` returns `void`, so it has no result to use"
            );
            assert!(!help.is_empty(), "`{owner}::{name}` has no help line");
        }
    }

    /// The classes that landed before a class carried a card of its own, and
    /// still owe one. A class is deleted from here the session it gains its
    /// [`ClassDoc`], the test below says so by name, and a class added after
    /// this list was written is never added to it: it lands with its card, as
    /// a member does. Goal `core-class-cards` is what empties the list.
    const CLASSES_STILL_OWING_A_CARD: &[&str] = &[];

    /// Every row, enum, constant and class carries its
    /// `rule:core-api/reference-card` card — the second of conventions.md's five
    /// edits, and the one nothing at a call site would miss. The types keep
    /// their `Option` and empty-string spellings for the emitter's sake
    /// ([`MethodDoc`] owns why), so *this* is where "not written yet" stops
    /// being a state a member can ship in. A class is the one exception, and
    /// only for the classes [`CLASSES_STILL_OWING_A_CARD`] names.
    ///
    /// A card's own fields are held to the same floor where a floor makes
    /// sense: a `short`, a `ret` and every `desc` are written, and
    /// [`MethodDoc::errors`] is the one field legitimately empty, since a
    /// member that throws nothing has nothing to list.
    #[test]
    fn every_registry_row_carries_a_reference_card() {
        nvs_footprint::every_card();
        let mut missing = Vec::new();
        for class in CLASSES {
            for method in class.members() {
                let Some(doc) = method.doc else {
                    missing.push(format!("{}::{} has no card", class.name, method.name));
                    continue;
                };
                if doc.short.trim().is_empty() {
                    missing.push(format!(
                        "{}::{}'s card has no `short`",
                        class.name, method.name
                    ));
                }
                if doc.ret.trim().is_empty() {
                    missing.push(format!(
                        "{}::{}'s card has no `ret`",
                        class.name, method.name
                    ));
                }
                for param in doc.params {
                    if param.desc.trim().is_empty() {
                        missing.push(format!(
                            "{}::{}'s card says nothing of `${}`",
                            class.name, method.name, param.name
                        ));
                    }
                    for key in param.shape {
                        if key.desc.trim().is_empty() {
                            missing.push(format!(
                                "{}::{}'s card says nothing of `{}.{}`",
                                class.name, method.name, param.name, key.key
                            ));
                        }
                    }
                }
                for error in doc.errors {
                    if error.desc.trim().is_empty() {
                        missing.push(format!(
                            "{}::{}'s card says nothing of when `{}` is thrown",
                            class.name, method.name, error.error
                        ));
                    }
                }
            }
            for constant in class.constants {
                if constant.desc.trim().is_empty() {
                    missing.push(format!(
                        "{}::{} has no description",
                        class.name, constant.name
                    ));
                }
            }
            match class.doc {
                Some(doc) if doc.short.trim().is_empty() => {
                    missing.push(format!("{}'s card has no `short`", class.name));
                }
                Some(_) => {}
                None if CLASSES_STILL_OWING_A_CARD.contains(&class.name) => {}
                None => missing.push(format!("{} has no card", class.name)),
            }
        }
        for owed in CLASSES_STILL_OWING_A_CARD {
            let carded = CLASSES
                .iter()
                .any(|class| class.name == *owed && class.doc.is_some());
            assert!(
                !carded,
                "{owed} now carries its card — delete it from `CLASSES_STILL_OWING_A_CARD`"
            );
        }
        for declared in ENUMS {
            let Some(doc) = declared.doc else {
                missing.push(format!("{} has no card", declared.name));
                continue;
            };
            if doc.short.trim().is_empty() {
                missing.push(format!("{}'s card has no `short`", declared.name));
            }
            for case in doc.cases {
                if case.desc.trim().is_empty() {
                    missing.push(format!(
                        "{}'s card says nothing of `{}`",
                        declared.name, case.name
                    ));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "{} registry entries ship undocumented — `rule:core-api/reference-card`, conventions.md's second edit:\n  {}",
            missing.len(),
            missing.join("\n  ")
        );
    }

    /// Each member a package may call on its own files with no grant takes its path first and
    /// needs `fs.read` and nothing else, so the checker's exception never covers a write.
    #[test]
    fn an_own_file_read_takes_a_path_first_and_needs_fs_read_alone() {
        for &(class, member) in OWN_FILE_READS {
            let rows: Vec<Option<nvs_config::Cap>> = CAPABILITIES
                .iter()
                .filter(|(owner, name, _)| *owner == class && *name == member)
                .map(|(_, _, cap)| *cap)
                .collect();
            assert_eq!(
                rows,
                [Some(nvs_config::Cap::FsRead)],
                "{class}::{member} must need `fs.read` alone"
            );
            let found = CLASSES
                .iter()
                .find(|each| each.name == class)
                .into_iter()
                .flat_map(|each| each.members())
                .filter(|method| method.name == member)
                .collect::<Vec<_>>();
            assert!(!found.is_empty(), "{class}::{member} is not registered");
            for method in found {
                assert!(
                    matches!(method.params.first(), Some(CoreTy::Path(_))),
                    "{class}::{member} must take its path first"
                );
            }
        }
    }

    /// A card states the fact, never the rule that decided it.
    ///
    /// `rule:core-api/reference-card`'s card is reference documentation for someone writing
    /// Novis, and it ships **raw** through `nvs meta --json`: `bun nv
    /// reference` rewrites citations on its way to the website, but that
    /// consumer never sees the rewrite, so "throws as `rule:core-classes/regex-two-tiers`'s two engines
    /// require" reaches a reader who has no copy of the rules and cannot follow it.
    /// The rule is therefore on the card itself rather than on any renderer —
    /// say *what is true*, and leave the reason to the Rust doc comment
    /// directly above the card, which is where a contributor looks.
    #[cfg_attr(
        miri,
        ignore = "it reads only the cards' static text, which has no memory for Miri to check, \
                  and scanning every card takes minutes under Miri"
    )]
    #[test]
    fn no_registry_card_cites_a_rule() {
        /// A rule citation, which is its token in backticks. The bare words
        /// `rule:` also end a sentence such as "under `stream`'s own rule:".
        fn cites(text: &str) -> bool {
            text.contains("`rule:")
        }

        nvs_footprint::every_card();
        let mut cited = Vec::new();
        let mut note = |place: String, text: &str| {
            if cites(text) {
                cited.push(format!("{place}: {text}"));
            }
        };
        for class in CLASSES {
            for method in class.members() {
                let Some(doc) = method.doc else { continue };
                let member = format!("{}::{}", class.name, method.name);
                note(format!("{member} short"), doc.short);
                note(format!("{member} ret"), doc.ret);
                for param in doc.params {
                    note(format!("{member} ${}", param.name), param.desc);
                    for key in param.shape {
                        note(format!("{member} ${}.{}", param.name, key.key), key.desc);
                    }
                }
                for error in doc.errors {
                    note(format!("{member} throws {}", error.error), error.desc);
                }
            }
            for constant in class.constants {
                note(format!("{}::{}", class.name, constant.name), constant.desc);
            }
        }
        for declared in ENUMS {
            let Some(doc) = declared.doc else { continue };
            note(format!("{} short", declared.name), doc.short);
            for case in doc.cases {
                note(format!("{}::{}", declared.name, case.name), case.desc);
            }
        }
        assert!(
            cited.is_empty(),
            "{} card field(s) cite a rule, which `nvs meta --json` ships verbatim \
             to a reader who has no copy of the rules — state the fact instead:\n  {}",
            cited.len(),
            cited.join("\n  ")
        );
    }

    /// A card says what the member does, never which PHP function it
    /// replaces or how it differs from one (`rule:programs/no-compatibility-promise`:
    /// no table maps a PHP function to a Novis one, and a card naming its PHP
    /// counterpart is a row of that table).
    ///
    /// A card may not name PHP, a PHP superglobal, or a PHP function, whether
    /// or not it says "PHP" beside it. The functions are
    /// `tools/data/php-functions.txt`, and [`php_names`] says which words count.
    /// PHP is named only where the member reads or writes something PHP
    /// itself produced, which is interop rather than translation; those
    /// members are listed in `INTEROP` by their full name.
    #[cfg_attr(
        miri,
        ignore = "it reads only the cards' static text, which has no memory for Miri to check, \
                  and scanning every card takes minutes under Miri"
    )]
    #[test]
    fn no_member_text_says_what_it_replaces_in_php() {
        // A bcrypt hash PHP wrote is one `verify` reads.
        const INTEROP: &[&str] = &["Core\\Password::verify"];

        nvs_footprint::every_card();
        let php = php_functions();
        let mut novis = BTreeSet::new();
        for class in CLASSES {
            novis.insert(short_name(class.name));
            novis.extend(class.members().map(|m| m.name.to_ascii_lowercase()));
            novis.extend(class.constants.iter().map(|c| c.name.to_ascii_lowercase()));
        }
        for declared in ENUMS {
            novis.insert(short_name(declared.name));
            if let Some(doc) = declared.doc {
                novis.extend(doc.cases.iter().map(|c| c.name.to_ascii_lowercase()));
            }
        }
        let mut named = Vec::new();
        let mut note = |owner: &str, place: String, text: &str| {
            let found = php_names(text, &php, &novis);
            if !found.is_empty() && !INTEROP.contains(&owner) {
                named.push(format!("{place} [{}]: {text}", found.join(", ")));
            }
        };
        for class in CLASSES {
            if let Some(doc) = class.doc {
                note(class.name, format!("{} short", class.name), doc.short);
            }
            for method in class.members() {
                let Some(doc) = method.doc else { continue };
                let member = format!("{}::{}", class.name, method.name);
                note(&member, format!("{member} short"), doc.short);
                note(&member, format!("{member} ret"), doc.ret);
                for param in doc.params {
                    note(&member, format!("{member} ${}", param.name), param.desc);
                    for key in param.shape {
                        note(
                            &member,
                            format!("{member} ${}.{}", param.name, key.key),
                            key.desc,
                        );
                    }
                }
                for error in doc.errors {
                    note(
                        &member,
                        format!("{member} throws {}", error.error),
                        error.desc,
                    );
                }
            }
            for constant in class.constants {
                let name = format!("{}::{}", class.name, constant.name);
                note(&name, name.clone(), constant.desc);
            }
        }
        for declared in ENUMS {
            let Some(doc) = declared.doc else { continue };
            note(declared.name, format!("{} short", declared.name), doc.short);
            for case in doc.cases {
                let name = format!("{}::{}", declared.name, case.name);
                note(&name, name.clone(), case.desc);
            }
        }
        assert!(
            named.is_empty(),
            "{} card field(s) name PHP or a PHP function — say what the member does instead:\n  {}",
            named.len(),
            named.join("\n  ")
        );
    }

    /// PHP's internal function names, without the list file's `#` head.
    fn php_functions() -> BTreeSet<&'static str> {
        include_str!("../../../tools/data/php-functions.txt")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect()
    }

    /// `Core\Arr` and `Arr::Order` as the lower-case last segment, `arr` and
    /// `order`.
    fn short_name(name: &str) -> String {
        let last = name.rsplit(['\\', ':']).next().unwrap_or(name);
        last.to_ascii_lowercase()
    }

    /// The PHP names `text` carries, in order: the word `PHP`, a superglobal
    /// written as code, and a PHP function that is written as code
    /// (`` `array_map` ``, `` `array_map(…)` ``, `` `socket_*` ``) or has an
    /// underscore in it. A word Novis uses for its own member, class, enum case
    /// or constant is not one, because `count` and `round` are both, and
    /// neither is a word in `NOT_PHP`.
    fn php_names(text: &str, php: &BTreeSet<&str>, novis: &BTreeSet<String>) -> Vec<String> {
        // Words that are PHP functions and mean something else first: a gettext alias, Novis's
        // `exit` and `clone`, the JOSE `dir` key algorithm, digest names, Unix commands, the Unix
        // `syslog` service and C's `printf`. The same list is `NOT_PHP` in
        // `tools/nv/test/php-names.test.ts`.
        const NOT_PHP: &[&str] = &[
            "_", "exit", "clone", "dir", "md5", "sha1", "crc32", "chmod", "chown", "symlink",
            "syslog", "printf",
        ];
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let is_php = |name: &str| {
            php.contains(name)
                && !NOT_PHP.contains(&name)
                && !novis.contains(&name.to_ascii_lowercase())
        };
        let mut found = Vec::new();
        if text.split(|c: char| !word(c)).any(|w| w == "PHP") {
            found.push("PHP".to_string());
        }
        // The odd pieces of a split on backticks are the spans written as code.
        for (i, piece) in text.split('`').enumerate() {
            if i % 2 == 0 {
                for w in piece.split(|c: char| !word(c)) {
                    if w.contains('_')
                        && w.starts_with(|c: char| c.is_ascii_lowercase())
                        && is_php(w)
                    {
                        found.push(w.to_string());
                    }
                }
                continue;
            }
            if let Some(rest) = piece.strip_prefix('$') {
                let name: String = rest.chars().take_while(|&c| word(c)).collect();
                let superglobal = name == "GLOBALS"
                    || (name.len() > 1
                        && name.starts_with('_')
                        && name[1..].chars().all(|c| c.is_ascii_uppercase()));
                if superglobal {
                    found.push(format!("${name}"));
                }
                continue;
            }
            let name: String = piece.chars().take_while(|&c| word(c)).collect();
            let after = &piece[name.len()..];
            let family = after == "*"
                && name.ends_with('_')
                && php.iter().any(|f| f.starts_with(name.as_str()));
            if family
                || ((after.is_empty() || after.starts_with('(') || after == "*") && is_php(&name))
            {
                found.push(name);
            }
        }
        found
    }

    #[test]
    fn php_names_finds_code_and_underscored_functions_and_skips_novis_words() {
        let php = BTreeSet::from(["array_map", "count", "strlen", "socket_create", "_", "exit"]);
        let novis = BTreeSet::from(["count".to_string()]);
        let names = |text: &str| php_names(text, &php, &novis);
        assert_eq!(names("as `array_map` does"), ["array_map"]);
        assert_eq!(names("as array_map does"), ["array_map"]);
        assert_eq!(names("the `strlen($s)` idiom"), ["strlen"]);
        assert_eq!(
            names("replaces `$_ENV` and `$GLOBALS`"),
            ["$_ENV", "$GLOBALS"]
        );
        assert_eq!(names("PHP's own"), ["PHP"]);
        assert_eq!(names("replaces `socket_*`"), ["socket_"]);
        // A Novis member, a word outside code, an allowed word and a longer code span are not PHP names.
        assert!(names("`count` entries, strlen, `_` and `exit`, `array_map_keys`").is_empty());
        assert!(names("`$name` or `$_` alone").is_empty());
    }

    /// `rule:core-api/reference-card`'s card keys itself by `rule:core-api/shape-rules` R2's names, so the two cannot
    /// be written independently: [`MethodDoc::params`] is one entry per
    /// positional parameter under the row's own [`CoreMethod::names`], then
    /// one per option of a trailing bag under the option's name.
    ///
    /// Before this, a card's parameter names were the only place a name
    /// existed and nothing could check them — [`ParamDoc::name`]'s own docs
    /// record that. Now the row is the name's home and the card is a
    /// description hung off it, which is a thing a test can hold.
    #[test]
    fn a_documented_rows_param_docs_agree_with_its_names() {
        nvs_footprint::every_card();
        for class in CLASSES {
            for method in class.members() {
                let Some(doc) = method.doc else { continue };
                let mut want: Vec<&str> = method.names.to_vec();
                want.extend(method.options().unwrap_or(&[]).iter().map(|o| o.name));
                let found: Vec<&str> = doc.params.iter().map(|param| param.name).collect();
                assert_eq!(
                    found, want,
                    "{}::{}'s reference card documents {found:?}, but the row declares {want:?}",
                    class.name, method.name
                );
            }
        }
    }

    /// [`Const::Built`] appears as a *constant's* value and nowhere else —
    /// see that variant's own docs for why a fresh instance materialized
    /// inside a borrowed argument list would have no owner.
    #[test]
    fn a_built_constant_is_never_a_default() {
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    assert!(
                        !matches!(option.default, Const::Built { .. }),
                        "{}::{} defaults `{}` to a built instance",
                        class.name,
                        method.name,
                        option.name
                    );
                }
                for default in method.defaults {
                    assert!(
                        !matches!(default, Const::Built { .. }),
                        "{}::{} defaults a parameter to a built instance",
                        class.name,
                        method.name
                    );
                }
            }
        }
    }

    /// Every [`Const::Built`] names a symbol its own class registers, and
    /// every [`CoreTy::Instance`]-typed constant is one — the two halves of
    /// "a constant that is an instance states the call that produces it".
    #[test]
    fn every_built_constant_names_a_member_of_its_own_class() {
        for class in CLASSES {
            for constant in class.constants {
                match constant.value {
                    Const::Built { symbol, .. } => assert!(
                        class.members().any(|method| method.symbol == symbol),
                        "{}::{} is built by `{symbol}`, which that class does not register",
                        class.name,
                        constant.name
                    ),
                    _ => assert!(
                        !matches!(constant.ty, CoreTy::Instance(_)),
                        "{}::{} is typed as an instance but is not built by one of its members",
                        class.name,
                        constant.name
                    ),
                }
            }
        }
    }

    /// An option typed as a `Core` enum names one this crate registers — the
    /// name is resolved rather than declared, so a typo would otherwise intern
    /// a type nothing can ever produce a value of.
    #[test]
    fn every_enum_typed_option_names_a_registered_enum() {
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    if let CoreTy::Enum(name) = option.ty {
                        assert!(
                            core_enum(name).is_some(),
                            "{}::{}'s option `{}` is typed as the unregistered enum `{name}`",
                            class.name,
                            method.name,
                            option.name
                        );
                    }
                }
            }
        }
    }

    /// Every parameter and return type in the registry, flattened — the walk
    /// the two [`CoreTy::EnumCase`] checks below share.
    fn every_type() -> impl Iterator<Item = (String, &'static CoreTy)> {
        CLASSES.iter().flat_map(|class| {
            class.members().flat_map(move |method| {
                let what = format!("{}::{}", class.name, method.name);
                method
                    .params
                    .iter()
                    .chain(std::iter::once(&method.return_ty))
                    .map(move |ty| (what.clone(), ty))
            })
        })
    }

    /// A [`CoreTy::EnumCase`] names an enum this crate registers *and* a case
    /// that enum actually has — [`every_enum_typed_option_names_a_registered_enum`]'s
    /// reason, one level narrower: a typo in the case would intern a type no
    /// expression can ever place against, so every call would report.
    #[test]
    fn every_enum_case_type_names_a_registered_case() {
        fn check(ty: &CoreTy, what: &str) {
            match ty {
                CoreTy::EnumCase(name, case) => {
                    let found = core_enum(name)
                        .unwrap_or_else(|| panic!("{what} names the unregistered enum `{name}`"));
                    assert!(
                        found.cases.iter().any(|(candidate, _)| candidate == case),
                        "{what} names `{name}::{case}`, which is not a case of it"
                    );
                }
                CoreTy::InstanceAt(_, args) => {
                    for arg in *args {
                        check(arg, what);
                    }
                }
                CoreTy::Array(inner)
                | CoreTy::Nullable(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Iterated(inner) => {
                    check(inner, what);
                }
                CoreTy::Union(members) => {
                    for member in *members {
                        check(member, what);
                    }
                }
                CoreTy::Options(options) => {
                    for option in *options {
                        check(&option.ty, what);
                    }
                }
                _ => {}
            }
        }
        for (what, ty) in every_type() {
            check(ty, &what);
        }
    }

    /// A case type is only ever a member of a union — see [`CoreTy::EnumCase`]
    /// for why a position admitting exactly one case is not a position at all.
    #[test]
    fn an_enum_case_type_only_appears_inside_a_union() {
        for (what, ty) in every_type() {
            assert!(
                !matches!(ty, CoreTy::EnumCase(..)),
                "{what} takes or answers a bare enum-case type"
            );
        }
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    assert!(
                        !matches!(option.ty, CoreTy::EnumCase(..)),
                        "{}::{}'s option `{}` is a bare enum-case type",
                        class.name,
                        method.name,
                        option.name
                    );
                }
            }
        }
    }

    /// A single-value type is only ever a member of a union — see
    /// [`CoreTy::SingleValueInt`] for why a position admitting exactly one number
    /// is not a position at all.
    #[test]
    fn a_single_value_type_only_appears_inside_a_union() {
        for (what, ty) in every_type() {
            assert!(
                !matches!(ty, CoreTy::SingleValueInt(_)),
                "{what} takes or answers a bare single-value type"
            );
        }
        for class in CLASSES {
            for method in class.members() {
                for option in method.options().unwrap_or(&[]) {
                    assert!(
                        !matches!(option.ty, CoreTy::SingleValueInt(_)),
                        "{}::{}'s option `{}` is a bare single-value type",
                        class.name,
                        method.name,
                        option.name
                    );
                }
            }
        }
    }

    /// `sort`'s bag spelled out, in ABI order — the one member whose options
    /// are all four kinds at once: two absent-by-default callbacks, an enum
    /// and a `bool`. The order is what
    /// `nvs_ir::lower::Lowering::lower_options_arg` flattens into, so a
    /// reordering here is a silently wrong call rather than a build failure.
    #[test]
    fn sort_declares_its_four_options_in_abi_order() {
        let sort = class(r"Core\Arr")
            .expect(r"Core\Arr is registered")
            .methods
            .iter()
            .find(|method| method.name == "sort")
            .expect("sort is registered");
        assert_eq!(sort.positional().len(), 1);
        let options = sort.options().expect("sort takes an options bag");
        let names: Vec<&str> = options.iter().map(|option| option.name).collect();
        assert_eq!(names, vec!["by", "order", "comparator", "preserveKeys"]);
        assert!(matches!(options[0].default, Const::Null));
        assert!(matches!(
            options[1].default,
            Const::EnumCase(r"Core\Arr::Order", "Asc")
        ));
        assert!(matches!(options[2].default, Const::Null));
        assert!(matches!(options[3].default, Const::Bool(false)));
    }

    /// `rule:core-api/identifier-casing`'s `SCREAMING_SNAKE_CASE` for every registered constant, and
    /// no name registered twice on one class — [`CoreClass::constant`]
    /// returns the first match, so a duplicate would silently hide the second.
    #[test]
    fn every_registered_constant_follows_the_casing_rules() {
        for class in CLASSES {
            let mut names: Vec<&str> = Vec::new();
            for declared in class.constants {
                assert!(
                    declared
                        .name
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
                    "{}::{} is not SCREAMING_SNAKE_CASE",
                    class.name,
                    declared.name
                );
                assert!(
                    declared.name.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{}::{} does not start with a letter",
                    class.name,
                    declared.name
                );
                names.push(declared.name);
            }
            let total = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(
                names.len(),
                total,
                "{} registers a constant twice",
                class.name
            );
        }
    }

    /// A constant's value is of its declared type. The two are written side by
    /// side and nothing else relates them, so this is the only thing standing
    /// between a typo and a `float`-typed `Core\Math::PI` that lowers to an
    /// `int` constant — a wrong program, not a build failure.
    #[test]
    fn every_registered_constant_matches_its_declared_type() {
        for class in CLASSES {
            for declared in class.constants {
                let agrees = matches!(
                    (&declared.ty, &declared.value),
                    (CoreTy::Bool, Const::Bool(_))
                        | (CoreTy::Int, Const::Int(_))
                        | (CoreTy::Uint, Const::Uint(_))
                        | (CoreTy::Float, Const::Float(_))
                        | (CoreTy::Str, Const::Str(_))
                        | (CoreTy::Bytes, Const::Bytes(_))
                        // An instance's own agreement is a different question
                        // — the *symbol* has to be one of this class's
                        // members — and
                        // `every_built_constant_names_a_member_of_its_own_class`
                        // is where it is asked.
                        | (CoreTy::Instance(_), Const::Built { .. })
                ) || matches!(
                    (&declared.ty, &declared.value),
                    // Which case the value names is
                    // `an_enum_typed_constant_names_a_case_of_its_own_enum`'s
                    // question; this one asks only that it is the same enum.
                    (CoreTy::Enum(typed), Const::EnumCase(valued, _)) if typed == valued
                );
                assert!(
                    agrees,
                    "{}::{} is typed {:?} and valued {:?}",
                    class.name, declared.name, declared.ty, declared.value
                );
            }
        }
    }

    /// An enum-typed constant names a case its enum registers. The checker
    /// folds the case to its integer, and a case the enum does not have would
    /// panic there on the first program that names the constant.
    #[test]
    fn an_enum_typed_constant_names_a_case_of_its_own_enum() {
        for class in CLASSES {
            for declared in class.constants {
                let Const::EnumCase(name, case) = declared.value else {
                    continue;
                };
                let found = core_enum(name).unwrap_or_else(|| {
                    panic!(
                        "{}::{} names unregistered enum {name}",
                        class.name, declared.name
                    )
                });
                assert!(
                    found.cases.iter().any(|(candidate, _)| *candidate == case),
                    "{}::{} names {name}::{case}, which {name} does not register",
                    class.name,
                    declared.name
                );
            }
        }
    }

    /// `Core\Math`'s eleven constants, spelled out, and
    /// the only place `PI` being a `float` and `INT_MAX` an `int` is stated
    /// twice on purpose. A row dropped from the registry fails here rather
    /// than only at `examples/numbers.nvs`.
    #[test]
    fn math_registers_the_eleven_constants_the_spec_names() {
        let math = class(r"Core\Math").expect(r"Core\Math is registered");
        let names: Vec<&str> = math.constants.iter().map(|found| found.name).collect();
        assert_eq!(
            names,
            vec![
                "PI",
                "TAU",
                "E",
                "EPSILON",
                "INT_MAX",
                "INT_MIN",
                "UINT_MAX",
                "FLOAT_MAX",
                "FLOAT_MIN",
                "NAN",
                "INFINITY",
            ]
        );
        assert!(matches!(
            math.constant("INT_MAX").map(|found| found.value),
            Some(Const::Int(i64::MAX))
        ));
        assert!(matches!(
            math.constant("UINT_MAX").map(|found| found.value),
            Some(Const::Uint(u64::MAX))
        ));
        assert!(math.constant("Pi").is_none());
    }

    /// The classes a [`CoreTy::Instance`] may name that [`CLASSES`] does not
    /// hold — the `Core\Error` exception tree, which `nvs_hir::errors::TREE`
    /// declares and `nvs_types::error_lib` seeds into the same class table a
    /// `Core` instance type is interned against.
    ///
    /// **`Core` is two rosters here exactly as it is for a `catch` name**, and
    /// this is the second one. It stays a written list rather than a reach into
    /// `nvs-hir` — which this crate does not depend on — because a row naming
    /// an exception class is a rare thing and a wrong name in one is caught by
    /// the conformance case that calls the member.
    /// `Core\Script\ExitReport::error` is the row that wanted it first.
    const EXCEPTION_TREE: &[&str] = &["Throwable"];

    /// The names a [`CoreTy::Instance`] may hold that are **interfaces** rather
    /// than classes — the compiler-declared global roster `nvs_hir::interfaces`
    /// holds, seeded into the same class table an instance type is interned
    /// against.
    ///
    /// A written list for [`EXCEPTION_TREE`]'s reason exactly, and a rare thing
    /// for the same reason: a member answers an interface only where the set of
    /// classes it means is open. `Core\Router\Match::parameters` is the row that
    /// wanted it first — a capture typed as a class built from text is any
    /// implementor of `Parses`, and no registered class names that set.
    const GLOBAL_INTERFACES: &[&str] = &[crate::router::PARSES_NAME];

    /// A `Core` alias is owned by a registered class, has a card, and names
    /// only registered classes. Its owner declares no constant or enum by the
    /// same name, since `Owner::Name` in a type means one thing.
    #[test]
    fn every_core_alias_has_a_registered_owner_and_classes() {
        for alias in ALIASES {
            let owner = class(alias.owner())
                .unwrap_or_else(|| panic!("{}: no class {}", alias.name, alias.owner()));
            assert!(!alias.doc.short.is_empty(), "{}: no card", alias.name);
            assert!(
                owner.constant(alias.short_name()).is_none() && core_enum(alias.name).is_none(),
                "{}: the name is also a constant or an enum",
                alias.name
            );
            let arms: &[CoreTy] = match &alias.ty {
                CoreTy::Union(arms) => arms,
                other => std::slice::from_ref(other),
            };
            for arm in arms {
                if let CoreTy::Instance(name) = arm {
                    assert!(class(name).is_some(), "{}: no class {name}", alias.name);
                }
            }
        }
    }

    /// A [`CoreProperty`] reads the slot of its own name, so every property
    /// names one of its class's [`CoreClass::slots`], and no two properties of
    /// a class share a name. A [`GENERIC_DEFAULTS`] entry is a generic class
    /// with fewer defaults than parameters, and a `CallableReturning` default
    /// names one of that class's parameters.
    #[test]
    fn a_core_property_names_one_of_its_slots() {
        for class in CLASSES {
            for (at, property) in class.properties.iter().enumerate() {
                assert!(
                    class.slots.contains(&property.name),
                    "{}::${} names no slot of its class",
                    class.name,
                    property.name
                );
                assert!(
                    class.properties[..at]
                        .iter()
                        .all(|earlier| earlier.name != property.name),
                    "{}::${} is declared twice",
                    class.name,
                    property.name
                );
            }
        }
        for (class, defaults) in GENERIC_DEFAULTS {
            let params = class_type_params(class)
                .unwrap_or_else(|| panic!("{class} has defaults and is not generic"));
            assert!(
                defaults.len() < params.len(),
                "{class}'s first type parameter is always written"
            );
            for default in *defaults {
                if let TypeDefault::CallableReturning(param) = default {
                    assert!(params.contains(param), "{class} has no parameter {param}");
                }
            }
        }
    }

    /// A [`CoreTy::Instance`] names a class this crate registers, in every
    /// position a type can appear — the same check
    /// `every_enum_typed_option_names_a_registered_enum` performs for an enum,
    /// and for the same reason: the name is *resolved*, so a typo would intern
    /// a class type nothing can ever produce a value of.
    #[test]
    fn every_instance_type_names_a_registered_class() {
        fn check(ty: &CoreTy, what: &str) {
            match ty {
                CoreTy::Instance(name) => assert!(
                    class(name).is_some()
                        || EXCEPTION_TREE.contains(name)
                        || GLOBAL_INTERFACES.contains(name)
                        || contract(name).is_some(),
                    "{what} names the unregistered class `{name}`"
                ),
                // The same question, plus the one only this variant can get
                // wrong: the arguments are positional against the class's
                // [`GENERIC_CLASSES`] row, so a name that is not generic at all
                // or a count that does not match its row would intern a class
                // type the checker refuses at every call site.
                CoreTy::InstanceAt(name, args) => {
                    assert!(
                        class(name).is_some() || EXCEPTION_TREE.contains(name),
                        "{what} names the unregistered class `{name}`"
                    );
                    let params = class_type_params(name).unwrap_or_else(|| {
                        panic!("{what} writes arguments for `{name}`, which is not generic")
                    });
                    assert_eq!(
                        params.len(),
                        args.len(),
                        "{what} writes {} argument(s) for `{name}`, which takes {}",
                        args.len(),
                        params.len()
                    );
                    for arg in *args {
                        check(arg, what);
                    }
                }
                CoreTy::Array(elem)
                | CoreTy::Nullable(elem)
                | CoreTy::Keys(_, elem)
                | CoreTy::Variadic(elem)
                | CoreTy::Iterated(elem) => check(elem, what),
                CoreTy::Union(members) => {
                    for member in *members {
                        check(member, what);
                    }
                }
                CoreTy::Options(options) => {
                    for option in *options {
                        check(&option.ty, what);
                    }
                }
                _ => {}
            }
        }
        for class in CLASSES {
            for method in class.members() {
                let what = format!("{}::{}", class.name, method.name);
                check(&method.return_ty, &what);
                for param in method.params {
                    check(param, &what);
                }
            }
        }
        for contract in CONTRACTS {
            for member in contract.members {
                let what = format!("{}::{}", contract.name, member.name);
                check(&member.return_ty, &what);
                for param in member.params {
                    check(param, &what);
                }
            }
        }
    }

    /// `rule:core-api/core-classes-are-sealed`: every class is sealed, and no
    /// interface a program's class implements is, so the link pass refuses
    /// the first and resolves the second.
    #[test]
    fn the_sealed_classes_are_the_classes_and_no_implementable_interface() {
        let sealed = sealed_classes();
        assert_eq!(sealed.len(), CLASSES.len());
        let implementable = DERIVE_INTERFACES
            .iter()
            .copied()
            .chain(CONTRACTS.iter().map(|contract| contract.name));
        for name in implementable {
            assert!(
                !sealed.contains(&name),
                "{name} is implementable and sealed"
            );
            assert!(link_targets().contains(&name), "{name} does not resolve");
        }
    }

    /// A [`CoreContract`] is held to [`CoreMethod`]'s two shape rules a
    /// program reads it by: one name per parameter, and a card on every
    /// member and on the interface itself.
    #[test]
    fn every_contract_member_names_its_parameters_and_carries_a_card() {
        for contract in CONTRACTS {
            assert!(
                contract.doc.is_some_and(|doc| !doc.short.trim().is_empty()),
                "{} has no card",
                contract.name
            );
            assert!(
                link_targets().contains(&contract.name),
                "{} is not a name an `implements` clause resolves",
                contract.name
            );
            for parent in contract.parents {
                assert!(
                    parent != &contract.name && super::contract(parent).is_some(),
                    "{} extends {parent}, which is not another contract",
                    contract.name
                );
            }
            for member in contract.members {
                let what = format!("{}::{}", contract.name, member.name);
                assert_eq!(member.names.len(), member.params.len(), "{what}");
                let doc = member.doc.unwrap_or_else(|| panic!("{what} has no card"));
                assert!(!doc.short.trim().is_empty(), "{what}'s card has no `short`");
                assert!(!doc.ret.trim().is_empty(), "{what}'s card has no `ret`");
                let documented: Vec<&str> = doc.params.iter().map(|param| param.name).collect();
                assert_eq!(
                    documented, member.names,
                    "{what}'s card names other parameters"
                );
            }
        }
    }

    /// The classes `rule:security/protocol-roster` closes the list of, and the
    /// two that carry a key for one of them.
    ///
    /// Written rather than derived, for [`EXCEPTION_TREE`]'s reason and one of
    /// its own: the roster is closed by that rule, so a new entry is a
    /// deliberate act that edits this line, and a derivation over "every class
    /// handed a `secret`" would sweep in `Core\Crypto`'s primitives — which
    /// answer key material, and are the one place that is right.
    const PROTOCOLS: &[&CoreClass] = &[
        &crate::signed_cookie::CLASS,
        &crate::csrf::CLASS,
        &crate::totp::CLASS,
        &crate::jwt::CLASS,
        &crate::jwt::KEY_SET,
        &crate::jwe::CLASS,
        &crate::jwe::KEY,
        &crate::signature::CLASS,
    ];

    /// `rule:security/verification-throws-and-compares-in-constant-time`'s
    /// second sentence, off the rows: no member of a protocol class hands a
    /// secret-derived value back for the caller to compare.
    ///
    /// Two claims, because a raw-value accessor can be either. **Nothing
    /// answers secret material at all**, so a key never leaves the protocol it
    /// was handed to. And **nothing answers text it was not handed a key to
    /// derive** — which is exactly what an accessor is: a member reading a
    /// stored value off a carrier takes no key, while `Totp::code` and
    /// `Csrf::issue` are given the secret they derive from in the same call. A
    /// member that compares instead answers a `bool` or an `int` and is reached
    /// by neither claim, which is the rule's own point: where a token is
    /// compared, the comparison is the exposed operation.
    ///
    /// **A member that derives from the deployment's configured key is the one
    /// other derivation**, and `CONFIGURED_KEY` below names each. `Csrf::token`
    /// seals a fresh nonce under `[http] csrf_key`, the key the server door
    /// checks with, so it is handed its key by the configuration rather than by
    /// an argument, and it still reads nothing back. A member is added there only
    /// when a configuration key, not a stored value, is what it derives from.
    ///
    /// This is what stands in for a test of constant-time behaviour, which is
    /// not reliably measurable in CI, so this test holds
    /// `rule:security/verification-throws-and-compares-in-constant-time` in its
    /// place.
    #[test]
    fn no_protocol_class_exposes_a_raw_value_accessor() {
        /// The classes a key reaches a member *inside*, since not every key is
        /// written as a `secret` leaf: an RSA key pair, a JWKS and a JWE key
        /// are objects holding one, and a row names the object.
        const CARRIERS: &[&str] = &[
            crate::crypto::KEY_PAIR_NAME,
            crate::jwt::KEY_SET_NAME,
            crate::jwe::KEY_NAME,
        ];

        /// Whether `ty` carries secret material anywhere inside it.
        fn secret(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::SecretBytes
                | CoreTy::SecretBlob(_)
                | CoreTy::SecretStr
                | CoreTy::SecretText(_)
                | CoreTy::SecretTaintedStr
                | CoreTy::SecretTaintedBytes => true,
                CoreTy::Array(inner)
                | CoreTy::Nullable(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Iterated(inner) => secret(inner),
                CoreTy::Union(members) | CoreTy::InstanceAt(_, members) => {
                    members.iter().any(secret)
                }
                CoreTy::Options(options) => options.iter().any(|option| secret(&option.ty)),
                CoreTy::Shape(arms) => arms
                    .iter()
                    .flat_map(|arm| arm.iter())
                    .any(|field| secret(&field.ty)),
                // A variant that carries no nested type carries no secret
                // either, and `CoreTy` is `non_exhaustive`.
                _ => false,
            }
        }

        /// Whether a parameter of `ty` hands the member key material — a
        /// `secret`, or one of the objects that holds one.
        fn keyed(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Instance(name) | CoreTy::InstanceAt(name, _) => CARRIERS.contains(name),
                CoreTy::Array(inner)
                | CoreTy::Nullable(inner)
                | CoreTy::Keys(_, inner)
                | CoreTy::Variadic(inner)
                | CoreTy::Iterated(inner) => keyed(inner),
                CoreTy::Union(members) => members.iter().any(keyed),
                CoreTy::Options(options) => options.iter().any(|option| keyed(&option.ty)),
                CoreTy::Shape(arms) => arms
                    .iter()
                    .flat_map(|arm| arm.iter())
                    .any(|field| keyed(&field.ty)),
                other => secret(other),
            }
        }

        /// Whether a value of `ty` is text a program could write `==` over —
        /// the shape a raw value comes back in, `bytes` included.
        fn comparable(ty: &CoreTy) -> bool {
            match ty {
                CoreTy::Str
                | CoreTy::Bytes
                | CoreTy::Text(_)
                | CoreTy::Path(_)
                | CoreTy::Program(_)
                | CoreTy::ClassName(_)
                | CoreTy::Blob(_)
                | CoreTy::TaintedStr
                | CoreTy::TaintedBytes => true,
                CoreTy::Nullable(inner) => comparable(inner),
                _ => false,
            }
        }

        /// The members that derive their answer from a key the configuration
        /// names, with the key each reads. The doc above says when one belongs.
        const CONFIGURED_KEY: &[(&str, &str)] = &[(r"Core\Csrf::token", "[http] csrf_key")];

        for held in PROTOCOLS {
            for method in held.members() {
                let what = format!("{}::{}", held.name, method.name);
                assert!(
                    !secret(&method.return_ty),
                    "{what} answers secret material, which a protocol hands to no caller"
                );
                let configured = CONFIGURED_KEY.iter().any(|(member, _)| *member == what);
                assert!(
                    !comparable(&method.return_ty) || method.params.iter().any(keyed) || configured,
                    "{what} answers text without being handed a key to derive it from, \
                     so it reads a value back for the caller to compare"
                );
            }
        }
    }

    /// A class's state is reachable and its members have something to read.
    /// Slots nothing can read are dead bytes on every instance, and an instance
    /// member on a class with no slots would be a method with no receiver state
    /// — either is a half-written class rather than a design.
    ///
    /// The one exception is a **handle**: a class whose slots something other
    /// than its own members read, and which no signature writes a member *on*.
    /// Its state is reachable, just not through itself, so it is listed here
    /// by name rather than given a member no signature writes.
    /// `Core\Regex\Pattern` is read by `Core\Regex`'s members.
    /// `Core\Script\Handle`'s one slot is read by the lowering of `await`, and
    /// its emptiness of members is the whole point of it
    /// ([`crate::script`]). `Core\IO\Lines`'s one slot is read by the
    /// `iterate()` on [`crate::instance`]'s dispatch roster — `Core\IO`
    /// writes `lines(string $path): Iterable<string>` and no member *on* the
    /// thing it answers with, so a `foreach` is the whole of its surface.
    /// `Core\Http\Target`'s two slots are read by the member that connects:
    /// `rule:http-server/allow-url-pins-the-address` pins an approved address into it, and a member
    /// handing that address back would let a program rebuild the request
    /// around a different one ([`crate::http`]).
    /// `Core\Cli\Color` and `Core\Cli\Style` hold the slots a
    /// `Core\Cli\Text`'s runs are rendered from: `rule:tooling/styling-is-a-value-not-a-grammar` writes
    /// two constructors and a shape of options and no member on either result,
    /// because a style is built and worn rather than interrogated.
    /// `Core\Html\Markup` is the sink carrier that belongs here —
    /// `value_to_string` reads its one slot — with
    /// `rule:core-classes/html-auto-escape` adding that it has no constructor either, a member taking
    /// a runtime string being the bypass that section closes
    /// ([`crate::html`]). `Core\Db\InList`'s one slot is read by the
    /// bind: `rule:core-classes/db-parameters`'s expansion marker is accepted at exactly one
    /// position and nowhere else, so a member answering the values back would
    /// be a surface on a thing whose whole content is where it may appear
    /// ([`crate::db`]). `Core\Request\BodyStream`'s one slot is written and
    /// read by the `advance()`/`current()` pair on [`crate::instance`]'s dispatch roster
    /// — `Core\IO\Lines`'s entry for `Core\IO\Lines`'s reason,
    /// `Core\Request` writing `bodyStream(): Iterable<bytes>` and no member on the
    /// thing it answers with. `Core\Db\Stream` is that entry again for `Core\Db`'s
    /// `stream()`, and its three slots are the connection's key, the block that
    /// opened it and the one row the walk is holding. `Core\Jwe\Key` is the
    /// same shape over a secret: its three slots are read by `Core\Jwe`'s two
    /// members and by nothing else, and a member handing the material back
    /// would be the accessor whose absence is the whole point of the class —
    /// `rule:security/jwe-compact-subset` writes four constructors and no
    /// member on what they answer ([`crate::jwe`]). `Core\Http\Part` is that
    /// shape over a request body: its slots are read where the body is framed
    /// and nowhere else, and a member answering the octets back would make a
    /// `file` part hold the file it exists in order not to hold
    /// ([`crate::http`]). `Core\Cache\SecretEntry` is `Core\Jwe\Key`'s shape
    /// again: a fill builds one, the sealing path reads its two slots, and a
    /// member answering the secret back would be a second door onto a value
    /// `getSecret` is the only door onto ([`crate::cache`]). `Core\Ldap\Change`
    /// is `Core\Db\InList`'s shape over a write: it has four
    /// constructors and no member on it, and `modify` is what reads its three
    /// slots ([`crate::ldap`]'s `write`). Classes have left
    /// this list, each the same way: `Core\Db\Connection` when `query` landed
    /// on it, `Core\Db\Rows` when its readers did, and `Core\Cli\Text` when
    /// `text()` did — its runs are still rendered by `value_to_string`, but a
    /// class with a member written on it is not a handle.
    ///
    /// The other exception is the mirror image: a class with members and **no
    /// slots**, because its receiver's whole state is the *context*'s rather
    /// than the object's. `Core\Socket` is the first —
    /// `rule:concurrency/a-connection-is-a-root-isolate` gives a connection
    /// isolate one peer and `rule:concurrency/a-connection-is-a-loop` makes
    /// `current()` a handle onto it,
    /// so the socket and the topic queue are `nvs_runtime::Ctx` fields that
    /// outlive every value a program makes from them. `Core\Response\Stream` is
    /// the second, over the same crate's writing half of a streaming response
    /// body: `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`
    /// gives a request one body, so the handle says a stream was opened and the
    /// context owns it ([`crate::response`]). A slot holding a copy of any of
    /// that would be a second owner of a descriptor, which is the one thing
    /// [`crate::instance`]'s first decision refuses. This list may only grow for
    /// that same reason — a class here has to be able to say which context field
    /// is its state.
    #[test]
    fn a_class_with_slots_has_instance_members_and_the_reverse() {
        /// A class whose state is its context's, so it has members and no
        /// slots — the doc above owns what qualifies one.
        const CONTEXTUAL: &[&str] = &[
            crate::socket::NAME,
            crate::sse::NAME,
            crate::response::STREAM_NAME,
        ];

        const HANDLES: &[&str] = &[
            r"Core\Regex\Pattern",
            nvs_runtime::CARRIER_HTML_MARKUP,
            crate::script::HANDLE_NAME,
            crate::io::LINES_NAME,
            crate::io::WALK_NAME,
            crate::io::STDIN_STREAM_NAME,
            crate::csv::ROWS_NAME,
            crate::json::ELEMENTS_NAME,
            crate::json::PIECES_NAME,
            crate::markdown::GROUPS_NAME,
            crate::http::TARGET_NAME,
            crate::http::IDENTITY_NAME,
            crate::http::PART_NAME,
            crate::http::stream::EVENTS_NAME,
            crate::http::stream::LINES_NAME,
            crate::http::stream::CHUNKS_NAME,
            crate::cli::COLOR_NAME,
            crate::cli::STYLE_NAME,
            crate::db::IN_LIST_NAME,
            crate::db::STREAM_NAME,
            crate::request::FILES_NAME,
            crate::request::PART_CONTENT_NAME,
            crate::jwe::KEY_NAME,
            crate::jwt::KEY_SET_NAME,
            crate::cache::SECRET_ENTRY_NAME,
            crate::ldap::CHANGE_NAME,
            crate::file_transfer::LISTING_NAME,
            crate::file_transfer::WALK_NAME,
            crate::file_transfer::CHUNKS_NAME,
            crate::zip::CHUNKS_NAME,
        ];
        for class in CLASSES {
            if HANDLES.contains(&class.name) {
                assert!(
                    !class.slots.is_empty() && class.instance.is_empty(),
                    "{} is listed as a handle but is not one",
                    class.name
                );
                continue;
            }
            if CONTEXTUAL.contains(&class.name) {
                assert!(
                    class.slots.is_empty() && !class.instance.is_empty(),
                    "{} is listed as contextual but is not one",
                    class.name
                );
                continue;
            }
            assert_eq!(
                class.slots.is_empty(),
                class.instance.is_empty(),
                "{} declares {} slot(s) and {} instance member(s)",
                class.name,
                class.slots.len(),
                class.instance.len()
            );
            let mut names: Vec<&str> = class.slots.to_vec();
            let total = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), total, "{} names a slot twice", class.name);
        }
    }

    /// `Core\Regex\Match`'s four members and two slots, spelled out — the first
    /// `Core`-owned instance, and the one place its member list is stated
    /// twice on purpose.
    #[test]
    fn the_first_core_owned_instance_declares_the_four_members_the_spec_names() {
        let found = class(r"Core\Regex\Match").expect(r"Core\Regex\Match is registered");
        assert!(found.methods.is_empty(), "a Match has no static member");
        let names: Vec<&str> = found.instance.iter().map(|found| found.name).collect();
        assert_eq!(names, vec!["group", "groups", "offset", "text"]);
        assert_eq!(found.slots, ["groups", "offset"]);
        // The receiver is implicit, so `text()` declares no parameter at all.
        assert!(found.instance[3].params.is_empty());
    }

    #[test]
    fn a_registered_class_is_found_by_name_and_an_unregistered_one_is_not() {
        assert!(class(r"Core\Arr").is_some());
        assert!(class(r"Core\Nope").is_none());
        assert!(class("Arr").is_none());
    }

    /// Every page under `docs/reference/core/` names a class the registry
    /// holds. A page for a class the registry does not know is one nobody can
    /// reach from a name, and it is reported here rather than deleted.
    #[test]
    fn every_intro_page_names_a_registry_class() {
        let orphans: Vec<&str> = intros::INTROS
            .iter()
            .filter(|(name, _)| class(name).is_none())
            .map(|(name, _)| *name)
            .collect();
        assert!(
            orphans.is_empty(),
            "pages naming no registry class: {orphans:?}"
        );
        assert!(
            !intros::INTROS.is_empty(),
            "the reference tree has pages, and none was compiled in"
        );
    }

    /// The page's front matter is cut and its body is kept whole.
    #[test]
    fn an_intro_starts_below_its_front_matter() {
        let intro = class(r"Core\Str")
            .and_then(CoreClass::intro)
            .expect("`Core\\Str` has a page");
        assert!(!intro.starts_with("---"));
        assert!(!intro.contains("keywords:"));
        assert!(intro.contains("`Core\\Str`"));
    }
}
