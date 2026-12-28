//! `Core\Test` — `rule:testing/assertions-are-typed`'s assertion surface, and the other half of the `QName` `#[Test]` already
//! names.
//!
//! The attribute and this class are deliberately **one name**: `#[Test]` marks
//! the method and `Test::assertEquals` is what its body calls, so a single
//! `use Core\Test;` places both. `nvs_types::derive::ATTRIBUTES` owns the
//! attribute half; this module is the class one, and until it existed the
//! assertion in `rule:testing/test-attribute`'s own worked example resolved against nothing at all.
//!
//! # Subject first, and generic
//!
//! Every member takes `$actual` then `$expected`, which is the **opposite** of
//! PHPUnit's order and falls out of
//! `rule:core-api/shape-rules` rather than
//! out of a preference. Because reversing the two is the single commonest
//! mistake in the ecosystem this language is migrated from, every failure
//! message below labels the sides `$actual` and `$expected` by **name**, so a
//! reversed call still reads correctly.
//!
//! Both of an equality member's parameters are one [`CoreTy::Var`], which is
//! what makes `rule:testing/assertions-are-typed`'s
//! "a type mismatch is a compile error" true with no rule of its own:
//! `nvs_types::generics` binds `T` from the first argument and substitutes it
//! through the signature, so the second is checked against the first's type by
//! the ordinary assignability check every `Core` call already goes through.
//!
//! # The three rows, and where they differ
//!
//! `rule:testing/assertions-are-typed`'s table is one comparison with two substitutions at the object row:
//!
//! * `assertSame` is [`nvs_runtime::identity`] — `rule:expressions/equality-semantics`'s table exactly,
//!   so two objects are the same object and nothing else is.
//! * `assertEquals` is that comparison with the object row replaced by
//!   `rule:classes/comparable`'s
//!   `compareTo`.
//! * `assertEqualsDeep` replaces it with the structural walk below.
//!
//! Writing them as one comparison rather than three is what keeps the scalar,
//! `string` and `array<T>` rows from drifting: those are `rule:expressions/one-equality-operator`'s, not
//! `rule:testing/assertions-are-typed`'s, and a second reading of them here would be a second set of
//! PHP-divergence decisions nothing keeps in step.
//!
//! **The object row's refusal is made when the comparison runs, not where it is
//! written.** Two objects under `assertEquals` whose `$actual` class declares no
//! `compareTo` are a catchable throw naming `assertEqualsDeep`, and that is the
//! bound this module holds to rather than the compile error
//! `rule:testing/assertions-are-typed` could also be read as promising:
//! refusing the program at its call site wants the argument's class graph,
//! which `nvs_types` holds and this crate does not, and the mistake surfaces
//! the moment the test runs — which is the next thing that happens to a
//! `#[Test]` method. The type mismatch beside it *is* a compile error, made by
//! the `T` above.
//!
//! # The three predicate rows, and the two types they had to decide
//!
//! `rule:testing/assertions-are-typed`'s example writes `assertTrue`, `assertNull` and `assertCount` beside the
//! table without giving them a signature, so each declares its subject here and
//! the choice is this module's:
//!
//! * `assertTrue` takes a **`bool`**, not a `mixed` resolved through `rule:expressions/truthy-positions`'s
//!   truthy table. That rule makes a *condition* the one place a value is tested
//!   without `as`, and an argument is not one.
//! * `assertNull` takes a **`mixed`**, `rule:types/conversion`'s one position that admits
//!   every type — a `?T` would refuse the non-`null` half of the union the
//!   question is about.
//! * `assertCount` takes an **`array<T>`** and a `uint`, which is
//!   `Core\Arr::count`'s own signature. A length is answered per domain in this
//!   library, so a union subject would be a fourth answer to "how long is it",
//!   decided by a tag rather than by the member the author named.
//!
//! `assertFalse` and `assertNotNull` take the subject of the member each one
//! negates.
//!
//! # The ordering rows
//!
//! `assertGreaterThan`, `assertGreaterThanOrEqual`, `assertLessThan` and
//! `assertLessThanOrEqual` order a pair as their operator does
//! ([`operator_order`]). Both operands are one [`CoreTy::Var`], which says
//! nothing about order, so `nvs_types::testing` refuses a pair the operator
//! cannot order at the written arguments. What it cannot see behind a `mixed`
//! throws here.
//!
//! # The text rows
//!
//! `assertContainsText` and `assertNotContainsText` search as
//! `Core\Str::contains` does ([`crate::str::first_match`]). `assertHasText` and
//! `assertNoText` take a `?string`, because `null` is no text, and count
//! Unicode white space as no text. Every text parameter is [`Qual::Neutral`]:
//! it accepts `tainted`, which is what page text is, and refuses `secret`,
//! because a failure prints its subject and a test report is one of
//! `rule:security/secret-sinks-refuse`'s sinks.
//!
//! The members over `T` and `mixed` that print a value refuse a `secret`
//! argument too: `nvs_types::testing` checks what the call site wrote.
//! [`call_shown`] prints [`REDACTED`] for a recorded argument whose parameter
//! is declared `secret`.
//!
//! # The two rows whose subject is a `callable`
//!
//! `assertThrows` (`rule:testing/assertions-are-typed`) and `assertDoesNotThrow` (`rule:testing/runner-is-strict`) are the one shape on
//! that roster that is not an assertion *about* its first argument: each runs
//! a `callable` and judges what came back. Both are written over the same
//! three edges — the body returned, the body threw, or the body ended the
//! request — and each consumes the throw it judged, so the assertion's own
//! `Core\Test\Failure` is what propagates rather than the exception it is
//! reporting. `assertDoesNotThrow` is also `rule:testing/runner-is-strict`'s way out of the empty-ledger
//! rule, which is why `nvs_cli::runner` names it there.
//!
//! Each member's own doc comment carries the argument in full.
//!
//! # The one row whose expectation is a string literal in the test
//!
//! `rule:testing/inline-snapshots`'s `assertMatchesInline` compares `Core\Debug::render`'s text against a
//! literal in the test body rather than against a `.snap` file beside it. Its
//! own doc comment owns why the renderer is borrowed rather than grown, and
//! which two other crates `nvs test --update` needs to write into that literal
//! — this one contributes the pair of texts and holds no span for either.
//!
//! # The ledger, and the one member that discharges from it
//!
//! `rule:testing/failure-ledger` gives an assertion two effects, not one: it throws `Core\Test\Failure`
//! *and* it records its outcome into a per-test ledger the test's own code
//! cannot reach — which is what abolishes the silently-passing test, since the
//! runner reads the ledger rather than the exception state. The ledger is
//! `nvs_runtime::Ctx`'s (its field's own docs own why it lives there), the two
//! writers are [`held`] and [`failed`], and every member here goes through one
//! of them on every edge. `Core\Test::expectFailure(callable)` is the only way
//! an entry ever leaves it.
//!
//! # What these members do with a qualifier
//!
//! `rule:security/unclassified-parameter-refuses-tainted`'s classification, and this class is the flat case: **every
//! member answers `void`, so every one of them is [`Qual::Neutral`] in every
//! parameter** — the `Qual` enum's own first bullet, with a return type that
//! carries even less than the `bool` that bullet is written about. Two of them
//! are worth saying out loud, because both look like they might be more.
//!
//! * **[`MESSAGE`]'s `message` is not a sink.** It really does reach a
//!   terminal — [`failed`] renders it into the line the runner prints — and a
//!   reader who knows `rule:tooling/terminal-output-is-a-sink`
//!   may expect the refusal there. The refusal is the *terminal's*, made once
//!   where the bytes are written and where control bytes are substituted
//!   visibly, not made a second time at every member whose text might one day
//!   arrive. A mark here would be a claim about a sink this module does not
//!   own.
//! * **`assertThrows`'s `$expected` is not [`Qual::Sink`] either.** It is a
//!   class name matched by [`nvs_runtime::Ctx::pending_conforms_to`], and
//!   [`Qual::Sink`] is `rule:security/sink-predicate`'s predicate — content that becomes an
//!   instruction something executes, which on disk is `rule:core-api/shape-rules` R11's four
//!   grammars plus `Core\IO`'s paths, where `..` and the separators direct the
//!   resolver. A name matched
//!   against a roster compiles nothing and executes nothing. The spelling a
//!   call uses is `Core\Test\Failure::class`, which folds to a constant, so a
//!   qualified argument does not arise in practice either.
//!
//! # `rule:testing/in-process-request`'s in-process request
//!
//! `request` runs a synthetic request through the program under test with no
//! socket and no port, and [`RESPONSE`]'s two accessors are what it answers
//! with. The mechanism is [`nvs_runtime::inproc`]'s and that module's doc is
//! the one home of it. What the request carries is
//! `rule:testing/in-process-request`'s signature.
//!
//! **`#[Test(server: true)]` is a separate mechanism, and this class holds one
//! word of it.** `rule:testing/in-process-request` justifies the two as answering measurably different
//! questions; the listener itself is the runner's — `nvs_cli::runner`'s
//! `TestServer` binds it, serves the program under test on it and retires it
//! with the test — and what is here is [`serverUrl`](CLASS), the address a test
//! reads it back at. That direction is why the member answers `null` rather
//! than throwing: it is an ordinary optional reading in every context, so it
//! can be asked from anywhere, and the positive half is asserted where a
//! listener can exist at all (`nvs-cli`'s own
//! `a_test_with_server_true_gets_an_ephemeral_listener`) rather than by a
//! `.nvst` case, no case ever being inside a `#[Test]`.
//!
//! A test reaching its own listener needs `rule:http-server/allow-url-pins-the-address`'s outbound pair granted —
//! `net.connect` for the host and `net.internal` for the loopback range
//! `rule:security/net-address-policy` denies — because `Core\Http\Client` is the way a program speaks HTTP and
//! nothing about a listener being the test's own widens that policy. That is a
//! real cost of the mechanism rather than an oversight; `Core\Test` handing
//! back an already-pinned `Core\Http\Target` would remove it, and `rule:testing/in-process-request` does
//! not decide between the two.
//!
//! # Decision: a double's descriptor is built here, at the call that asks for one
//!
//! `Core\Test::double<Clock>({ now: fn (): Instant => … })` answers a value that
//! **is** a `Clock` (`rule:testing/doubles`), which means a
//! [`nvs_runtime::ClassDesc`] naming `Clock` among the classes an instance also
//! is and carrying a method row per interface method. Two places could build
//! it: `nvs-ir`, synthesizing a class per call site the way its `lower_new`
//! already rewrites `new` on a `Core` class, or this crate, at the moment the
//! helper runs.
//!
//! **It is built here, and `nvs-ir` learns nothing about doubles at all.** Read
//! properly, that precedent points this way: `lower_new` lowers to a *call to
//! this crate's helper*, and the one thing the call site owes such a helper is
//! the class it wrote, which [`crate::registry::WRITTEN_CLASS_MEMBERS`] already
//! delivers as argument 0 — the interface's own descriptor, ahead of everything
//! including a receiver. So `double` is an ordinary `InstKind::CoreCall` on a
//! roster the front end already reads. A synthesized class would instead put a
//! class *the author never wrote* into the program's own class list, where every
//! consumer that walks one meets it, and `nvs-ir` would be assembling a method
//! table out of addresses only this crate holds.
//!
//! **The helper has everything the rows need.** The interface's descriptor is
//! what the double conforms to; the shape argument is an object whose own
//! descriptor is a `$shape{…}` class ([`nvs_runtime::ClassDesc::is_shape`])
//! whose field names are the method names and whose slots hold the callables;
//! and for `partial`, `$real`'s descriptor names the methods the shape does not
//! override. Each callable carries its declared arity and parameter tags in its
//! own slots, which `nvs_runtime`'s callable module owns. A
//! [`nvs_runtime::MethodRow`] a double publishes has the callable's tags, so a
//! call that arrives through an erased view is checked against the body that
//! will answer it, by the one implementation `check_param_tags` already is.
//!
//! **A row's count is the method's and not the callable's.** A callable may
//! declare fewer parameters, and a call still passes every argument. The
//! double owns them all, so it records and releases them all, and
//! [`nvs_runtime::call_callable`] passes on the leading ones that the callable
//! takes. The count comes from the checker with the call
//! ([`crate::registry::ANSWERED_COUNT_MEMBERS`]). An interface's descriptor
//! carries a [`nvs_runtime::MethodRow`] for a *default* body and for nothing
//! else — `nvs_types::layout::ClassLayout::methods` keeps only bodied methods,
//! because a bodiless declaration names no code — so the interface cannot be
//! asked what it declares, and the shape's fields are the whole list. A
//! `partial` therefore reads its **delegated** half off `$real`'s method table
//! instead, that class being where the shape of a call it does not answer
//! itself is written down; a row is published for every method behind it but
//! its constructor and the interface defaults it does not override, which is
//! why the ceiling can refuse a partial whose real class is fat while the
//! interface it stands in for is small. A skipped default runs its interface
//! body on the partial, as it does on a plain double.
//!
//! **The rows are not `native`.** That flag is an ownership claim and not a
//! "written in Rust" one — the two readers of it in `nvs_runtime::dispatch`
//! refuse such a row outright — and a double's row is reached by
//! `nvs_ir::ir::InstKind::CallVirtual`, which *transfers* its arguments. So a
//! trampoline releases what it was handed, exactly as [`crate::cursor`]'s
//! roster symbols release slot 0, and the row reads to every caller as the
//! compiled method it stands in for.
//!
//! **One descriptor per `(interface, real class, rows)`**, in a
//! table this module leaks on [`crate::instance`]'s terms and for its reasons.
//! That triple is decided by what a call site *wrote*, so the table is
//! O(call sites) and not O(doubles made), and two doubles from one call site
//! are one class — which is what a `get_class` comparison and
//! `Core\Debug::render` read. [`nvs_runtime::ClassTable::define`] takes its
//! parents as ids of its own table and an interface's is not one, so
//! [`nvs_runtime::ClassTable::define_conforming`] beside it names a parent by
//! address instead. That address belongs to the compiled unit that made the
//! double, under `nvs test` and `nvs run` alike, and a unit's descriptors are
//! freed with it. Two bounds keep the parent live. A double is charged to its
//! request, and a request never outlives the unit running it. The class is
//! reused only when its `Key` matches the live interface's address, parents
//! and name again, so a class defined under a freed unit is never handed out.
//!
//! **What it spends:** one leaked descriptor per distinct call site, once per
//! process; one object per double, `FIELDS_OFFSET` bytes plus 16 per method and
//! two more slots, charged to the test's request and released with it; one
//! array append per recorded call. Nothing on a served request.
//!
//! # Decision: a trampoline carries its slot in its own identity
//!
//! [`nvs_runtime::MethodRow::code`] is a bare address with no data word beside it, so a
//! trampoline cannot be *handed* which method it is standing in for — it has to
//! **be** it. This module publishes a fixed table of native functions, one
//! generated per slot, and row *i* of a double's method table is entry *i* of
//! that table. Nothing is stored per double to recover the slot, and no lookup
//! runs to find it.
//!
//! The double's fields are its state: slot 0 the call record, slot 1 `$real`
//! (or `null`), and slot `2 + i` the callable answering method *i*, the methods
//! in the order [`nvs_runtime::ClassTable::set_methods`] sorts their rows.
//! Every field name carries a `$`, which no property name can, so an erased
//! `$double->now` (`rule:types/erased-member-access`) finds nothing and the
//! representation stays unspellable; the trampoline reads its own method name
//! back out of [`nvs_runtime::ClassDesc::field_name`] and drops the sigil,
//! which is both what the recorded call is keyed by and how the row carrying
//! its arity is found.
//!
//! An interface with more methods than that table is long is refused by
//! `double` as a `LogicError` naming both counts. A generated table has to have
//! a length, and this one is set well above the interfaces a test doubles;
//! the whole of what it costs is that many native functions in the binary, once
//! per process and nothing per double.
//!
//! Three alternatives were rejected. A **data word on [`nvs_runtime::MethodRow`]** spends
//! eight bytes per method per class in *every* program, and widens the one
//! struct every virtual call reads, to serve a member no build lowers.
//! **Emitting a thunk per slot at the call site** is real code emission, in a
//! backend that would be learning about doubles to do it, and the double is
//! built by a native helper that holds no emitter. **One shared trampoline
//! recovering its slot by finding its own address in the receiver's method
//! table** cannot work at all: every row holds that same address, so the scan
//! has nothing to tell them apart with.
//!
//! A method the shape leaves unimplemented publishes no row, and a call
//! reaching one falls through to the fallback a bodiless declaration names —
//! `nvs_runtime::nvs_abstract_method`'s reported `FATAL` — rather than to
//! anything unchecked. **No checked program reaches that fallback**:
//! `nvs_types::conformance`'s walk refuses a shape leaving a method of the
//! interface unanswered (`E0825`) and one naming a method the interface does
//! not declare (`E0826`), where the call is written. The floor stays because
//! this helper's own argument list is `Value`s, and what it must never do with
//! one it cannot explain is dispatch.
//!
//! **The record is read by name, and the name is written as `Mailer::send`.**
//! `rule:testing/interaction-after-the-fact`'s reference is spelled bare —
//! the call site writes it where a class constant would go — and the design
//! call this module makes is that it is *admitted by the row*: a parameter
//! written [`crate::registry::CoreTy::MethodRef`] is the whole set of positions
//! the spelling means anything at, `nvs_types::core_lib::method_ref_param`
//! reads that set back off the row, and everywhere else `Class::name` stays the
//! undefined constant it reads as. The checker folds the reference to the
//! method's own name there and then, so what a helper below is handed is a
//! `Tag::Str` and nothing about the ABI knows a reference exists. The
//! method-reference syntax the goal held in reserve is not used: a
//! `Mailer::send(...)` names an *instance* method with no receiver, which is a
//! frame `nvs-ir` cannot lower, and a callable carries no name for the record to
//! be keyed by.

use nvs_runtime::{Ctx, Fault, SlotKey, Tag, ThrownClass, Value, identity};

pub(crate) mod commands;
pub(crate) mod hooks;
pub(crate) mod records;
pub(crate) mod run;

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreField, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc,
    ParamDoc, Qual, ShapeKeyDoc, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Test`'s fully-qualified name, written once so the registry row, the
/// failure messages and `nvs_types::derive`'s attribute roster cannot drift
/// apart.
pub(crate) const NAME: &str = r"Core\Test";

/// The one type variable every assertion's two subjects share — see this
/// module's docs for what it buys.
const T: CoreTy = CoreTy::Var("T");

/// `{ message?: string }` — `rule:core-api/shape-rules` R2's trailing bag, and `rule:testing/assertions-are-typed`'s own
/// `{ message: "a fresh user is active" }`.
///
/// [`Const::Null`] rather than an empty `string` because "not given" and
/// `{ message: "" }` are one thing to a reader and the helper takes the same path
/// for both; the option's declared type stays `string`, which is what a call
/// site may write.
const MESSAGE: &[CoreOption] = &[CoreOption {
    name: "message",
    ty: CoreTy::Text(Qual::Neutral),
    default: Const::Null,
}];

/// `{ times?: uint, with?: array<mixed>, message?: string }` —
/// `Core\Test::assertCalled`'s bag, and the only one on this class wider than
/// [`MESSAGE`].
///
/// Both of the new options narrow what counts as the call being looked for, and
/// each is [`Const::Null`] for [`MESSAGE`]'s reason: a call written with
/// neither asserts on the method's name alone, which is what
/// `rule:testing/interaction-after-the-fact` gives as the default reading. They
/// are options rather than parameters because a test that only asks *whether*
/// is the common case and has nothing to write in either slot.
///
/// `message` is here so that this member reports a failure the way every other
/// assertion does (`rule:testing/assertions-are-typed`); the stage's prose
/// names the two that are new, not the one the whole class carries.
const CALLED: &[CoreOption] = &[
    CoreOption {
        name: "times",
        ty: CoreTy::Uint,
        default: Const::Null,
    },
    CoreOption {
        name: "with",
        ty: CoreTy::Array(&CoreTy::Mixed),
        default: Const::Null,
    },
    CoreOption {
        name: "message",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
];

/// `{ within: Duration }` — `Core\Test::assertCompletes`'s budget, a
/// `rule:core-api/shape-parameter` shape rather than a [`MESSAGE`]-style bag.
///
/// A bag's option is optional by construction and there is no duration this
/// member could pick on a call site's behalf, so the one thing it takes has to
/// be a field with no default — which is a shape, and which keeps
/// `rule:testing/task-tree-and-virtual-clock`'s own spelling, `{ within: Duration::millis(50) }`, rather than trading
/// it for a bare positional `Duration`.
const WITHIN: &[&[CoreField]] = &[&[CoreField {
    name: "within",
    ty: CoreTy::Instance(crate::time::DURATION_NAME),
    default: None,
}]];

/// `rule:core-api/shape-flattens-at-the-abi`'s flattening of [`WITHIN`] at
/// `assertCompletes`, as ABI slots: the body, the shape's one field, then the
/// trailing [`MESSAGE`] bag's one option. A shape has no runtime
/// representation, so these three are what the helper is handed and this is the
/// only place the numbers are written.
const BODY_ARG: usize = 0;
/// See [`BODY_ARG`].
const WITHIN_ARG: usize = 1;
/// See [`BODY_ARG`].
const COMPLETES_MESSAGE_ARG: usize = 2;

/// `{json?, body?, headers?}` — what a registered answer comes back with, as
/// `rule:testing/an-outbound-call-is-answered-from-a-table` writes the bag.
///
/// **`json` and `body` are two spellings of one slot**, not two things a reply
/// can hold: `json` is the value written to JSON where it is registered, so a
/// test naming an object never writes `Core\Json::encode` by hand and never
/// quotes a document into a string literal, and `body` is the bytes for
/// everything that is not a JSON document. An answer naming both is a
/// `LogicError` rather than a precedence rule nobody would remember.
///
/// The status is a parameter and not an option because every answer has one —
/// `rule:core-api/shape-rules` R2's bag is for what a call may leave out, and a
/// reply with no status is not a reply.
/// What a registered answer's `body` may be: text, or the octets of a reply
/// that is not text at all.
const ANSWER_BODY: &[CoreTy] = &[CoreTy::Text(Qual::Neutral), CoreTy::Blob(Qual::Neutral)];

/// What one entry of a registered answer's `headers` may be: the field's one
/// line, or every line a reply carried under that name.
const ANSWER_HEADER: &[CoreTy] = &[
    CoreTy::Text(Qual::Neutral),
    CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
];

/// What one frame of a scripted peer may be: RFC 6455's two payload kinds, as
/// the element's own type rather than a mode string beside it
/// (`rule:core-api/no-mode-strings`). The pair `Core\Http\Socket` splits into
/// two members for the qualifier's sake is one union here, because a script is
/// a value a test writes rather than a parameter a `tainted` argument could
/// reach. Both arms are sinks, so `answerSocket`'s list refuses a `tainted`
/// frame.
const PEER_FRAME: CoreTy = CoreTy::Union(&[CoreTy::Text(Qual::Sink), CoreTy::Blob(Qual::Sink)]);

/// A scripted peer's one option: which subprotocol its `101` chose.
///
/// A bag rather than a third parameter, for [`ANSWER`]'s reason — what a peer
/// may leave out belongs after what every peer has, and a handshake that chose
/// no subprotocol is the ordinary case.
const PEER: &[CoreOption] = &[CoreOption {
    name: "protocol",
    ty: CoreTy::Text(Qual::Neutral),
    default: Const::Null,
}];

const ANSWER: &[CoreOption] = &[
    // `Const::NeverWritten` and not a `Null`, which is what a `mixed` option
    // owes `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`:
    // `null` is a JSON document a test may mean, so the two have to arrive
    // under different tags.
    CoreOption {
        name: "json",
        ty: CoreTy::Mixed,
        default: Const::NeverWritten,
    },
    // `string|bytes` because a reply is where the two differ: an image or an
    // archive is a body a test has to be able to register, and
    // `Core\Http\Response::bytes` is the member that reads one back.
    CoreOption {
        name: "body",
        ty: CoreTy::Union(ANSWER_BODY),
        default: Const::Null,
    },
    // The `array<string>` shape `Core\Http\Options` writes its request headers
    // as, one door over, so a test registering a reply and a program making a
    // call spell a header map the same way — widened by one arm, because a
    // reply is the direction where a field arrives twice and a map keyed by
    // name could hold only the second of them. A list under one key is those
    // lines, and `Core\Http\Response::headers` is what reads them back.
    CoreOption {
        name: "headers",
        ty: CoreTy::Array(&CoreTy::Union(ANSWER_HEADER)),
        default: Const::EmptyArray,
    },
    // A `Core\Http\TlsInfo` and not a bag of its fields, because an option is
    // never itself a bag: `Core\Test::tlsSession` is the member that takes the
    // fields and builds one.
    CoreOption {
        name: "tls",
        ty: CoreTy::Instance(crate::http::TLS_INFO_NAME),
        default: Const::Null,
    },
];

/// `Core\Test::tlsSession`'s options, one per `Core\Http\TlsInfo` member that
/// a test may choose, in that class's member order. Every one has a default,
/// so `tlsSession()` alone is a verified TLS 1.3 session.
const TLS_SESSION: &[CoreOption] = &[
    CoreOption {
        name: "version",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "cipher",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "verified",
        ty: CoreTy::Bool,
        default: Const::Bool(true),
    },
    CoreOption {
        name: "subject",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "issuer",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "expiry",
        ty: CoreTy::Instance(crate::time::INSTANT_NAME),
        default: Const::Null,
    },
];

/// The subject a described session's leaf carries when the test names none.
const DEFAULT_TLS_SUBJECT: &str = "CN=example.com";
/// The issuer a described session's CA carries when the test names none.
const DEFAULT_TLS_ISSUER: &str = "CN=Novis Test CA";
/// How long after the test's clock a described session's leaf expires when
/// the test names no expiry: ninety days, the lifetime most public
/// certificates are issued for.
const DEFAULT_TLS_LIFETIME: std::time::Duration = std::time::Duration::from_secs(90 * 86_400);

/// What a synthetic request's `body` may be: text, the octets of a body that
/// is not text at all, or a `Core\Http\Part`, which is every raw body
/// `Core\Http\Client` can send.
///
/// [`ANSWER_BODY`]'s pair, in the other direction and for the second half of
/// its reason: the bodies a request test is written for are the ones a
/// `string` cannot hold. A payload that is not UTF-8 is exactly what
/// `Core\Request::body()` refuses and `Core\Request::bytes()` answers
/// (`rule:types/string-is-utf8`), so a bag admitting text alone could not
/// describe the request that pins either of them.
const REQUEST_BODY: &[CoreTy] = &[
    CoreTy::Text(Qual::Neutral),
    CoreTy::Blob(Qual::Neutral),
    CoreTy::Instance(crate::http::PART_NAME),
];

/// `Core\Test::request`'s `{headers?: array<string>, body?: string|bytes,
/// mount?: string}` — the halves of a request a verb and a path do not
/// describe.
///
/// A bag rather than two more parameters, on [`ANSWER`]'s reading of
/// `rule:core-api/shape-rules` R2: every request has a verb and a path, and
/// most of the ones a test writes carry neither a field line nor a body.
///
/// **`headers` is `Core\Http\Options`' shape**, read by that class's own walk
/// ([`crate::http::headers_of`]), so a test describing a request and a program
/// making one spell a header map the same way and the names arrive as they were
/// written.
///
/// **`body`'s default is [`Const::Null`] and not an empty `bytes`**: a request
/// that carries no body and one that carries an empty body are different facts
/// (RFC 9110 § 8.6) that reach a program differently, so "not given" cannot be
/// spelled by a value the option's own type admits.
///
/// **`mount` defaults to `""` and not to [`Const::Null`]**, for the opposite
/// reason: a request that reached no mount and one whose door stripped nothing
/// are the same fact, which is what `rule:routing/a-request-reads-its-mount`
/// makes `Core\Request::mount()` never-`null` for.
///
/// **`captures` is `Core\Request\Mount::captures()`' shape**: a list of
/// strings, `{1}` first, and the empty list for a mount whose prefix holds no
/// glob. The prefix and its captures are two fields of one mount row
/// (`nvs_runtime::InboundSpec::set_mount`), so `captures` without a `mount` is
/// a request no door could have produced — the root has no glob to capture —
/// and [`described`] throws a `LogicError` for it rather than handing a program
/// captures under an empty prefix. Keys are not read: a map passed here is a
/// defect too, and it is refused for the same reason.
///
/// **`clientIp` and `scheme` are stated, never derived**
/// (`rule:testing/in-process-request`): they are what the `[server]
/// trusted_proxies` walk would have settled on, so they default to
/// [`Const::Null`] — no address, and `http` — and no header the bag carries
/// changes them. **`cookies` is a map of name to value**, sent as one `cookie`
/// field line by `nvs_runtime::InboundSpec::push_cookie`, as a `.nvt` case's
/// `--COOKIE--` is. The three are appended after `captures` so every earlier
/// option keeps its argument slot.
///
/// **`json`, `form`, `contentType` and `multipart` are `Core\Http\Client`'s
/// body keys**, appended after `scheme` and read by that class's own walk
/// ([`crate::http::spec_body_of`]), so a test writes a request body the way a
/// program writes one. `body` also takes a `Core\Http\Part`, as the client's
/// does. Two bodies, or `contentType` without `body`, do not compile, by the
/// client's rule (`crate::registry::request_body_rule`).
const REQUEST_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "headers",
        ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "body",
        ty: CoreTy::Union(REQUEST_BODY),
        default: Const::Null,
    },
    // A sink, and so is `mountName`: `Core\Request\Mount` returns both as plain
    // text, because under a server the configuration gives them.
    CoreOption {
        name: "mount",
        ty: CoreTy::Text(Qual::Sink),
        default: Const::Str(""),
    },
    CoreOption {
        name: "captures",
        ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "cookies",
        ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "clientIp",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "scheme",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    // `Const::NeverWritten` for the client's reason: the JSON document `null`
    // is a body a test may mean.
    CoreOption {
        name: crate::http::JSON_OPTION,
        ty: CoreTy::Mixed,
        default: Const::NeverWritten,
    },
    CoreOption {
        name: crate::http::FORM_OPTION,
        ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
        default: Const::Null,
    },
    CoreOption {
        name: crate::http::CONTENT_TYPE_OPTION,
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: crate::http::MULTIPART_OPTION,
        ty: CoreTy::Array(&MULTIPART_FIELD),
        default: Const::Null,
    },
    // Last, so every earlier option keeps its argument slot.
    CoreOption {
        name: "mountName",
        ty: CoreTy::Text(Qual::Sink),
        default: Const::Null,
    },
];

/// What one key of `Core\Test::request`'s `multipart` map is: a value, or a
/// `Core\Http\Part` sent under its own name and type.
const MULTIPART_FIELD: CoreTy = CoreTy::Union(&[
    CoreTy::Text(Qual::Neutral),
    CoreTy::Instance(crate::http::PART_NAME),
]);

/// The argument slots of `Core\Test::request`'s body keys, for
/// [`crate::http::spec_body_of`]: two for the verb and the path, then
/// [`REQUEST_OPTIONS`] in order.
const REQUEST_BODY_SLOTS: crate::http::BodySlots = crate::http::BodySlots {
    json: 9,
    form: 10,
    body: 3,
    content_type: 11,
    multipart: 12,
};

/// `Core\Test`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "The methods you call inside a `#[Test]` method. They check a result, move the fixed \
            clock and give fake replies to the web requests your code sends. `nvs test` runs the \
            test and reports each check that fails.",
};

/// `Core\Test`'s registry rows — `rule:testing/assertions-are-typed`'s three equality members, the three
/// predicate ones its example writes beside them, and `rule:testing/failure-ledger`'s `expectFailure`.
/// See
/// [`crate::registry::CLASSES`].
///
/// `rule:testing/assertions-are-typed`'s assertion surface: testing is a
/// language feature, and `Core\Test` is the same `QName` `#[Test]` names.
// rank: 460
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "assertSame",
            names: &["actual", "expected"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_same",
            doc: Some(&ASSERT_SAME_DOC),
        },
        CoreMethod {
            name: "assertEquals",
            names: &["actual", "expected"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_equals",
            doc: Some(&ASSERT_EQUALS_DOC),
        },
        CoreMethod {
            name: "assertEqualsDeep",
            names: &["actual", "expected"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_equals_deep",
            doc: Some(&ASSERT_EQUALS_DEEP_DOC),
        },
        CoreMethod {
            name: "assertNotSame",
            names: &["actual", "expected"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_not_same",
            doc: Some(&ASSERT_NOT_SAME_DOC),
        },
        CoreMethod {
            name: "assertNotEquals",
            names: &["actual", "expected"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_not_equals",
            doc: Some(&ASSERT_NOT_EQUALS_DOC),
        },
        CoreMethod {
            name: "assertGreaterThan",
            names: &["actual", "limit"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_greater_than",
            doc: Some(&ASSERT_GREATER_THAN_DOC),
        },
        CoreMethod {
            name: "assertGreaterThanOrEqual",
            names: &["actual", "limit"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_greater_than_or_equal",
            doc: Some(&ASSERT_GREATER_THAN_OR_EQUAL_DOC),
        },
        CoreMethod {
            name: "assertLessThan",
            names: &["actual", "limit"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_less_than",
            doc: Some(&ASSERT_LESS_THAN_DOC),
        },
        CoreMethod {
            name: "assertLessThanOrEqual",
            names: &["actual", "limit"],
            params: &[T, T, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_less_than_or_equal",
            doc: Some(&ASSERT_LESS_THAN_OR_EQUAL_DOC),
        },
        CoreMethod {
            name: "assertTrue",
            names: &["actual"],
            params: &[CoreTy::Bool, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_true",
            doc: Some(&ASSERT_TRUE_DOC),
        },
        CoreMethod {
            name: "assertFalse",
            names: &["actual"],
            params: &[CoreTy::Bool, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_false",
            doc: Some(&ASSERT_FALSE_DOC),
        },
        CoreMethod {
            name: "assertNull",
            names: &["actual"],
            params: &[CoreTy::Mixed, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_null",
            doc: Some(&ASSERT_NULL_DOC),
        },
        CoreMethod {
            name: "assertNotNull",
            names: &["actual"],
            params: &[CoreTy::Mixed, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_not_null",
            doc: Some(&ASSERT_NOT_NULL_DOC),
        },
        CoreMethod {
            name: "assertCount",
            names: &["actual", "expected"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::Uint,
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_count",
            doc: Some(&ASSERT_COUNT_DOC),
        },
        CoreMethod {
            name: "assertContains",
            names: &["actual", "expected"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                T,
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_contains",
            doc: Some(&ASSERT_CONTAINS_DOC),
        },
        CoreMethod {
            name: "assertContainsText",
            names: &["actual", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_contains_text",
            doc: Some(&ASSERT_CONTAINS_TEXT_DOC),
        },
        CoreMethod {
            name: "assertNotContainsText",
            names: &["actual", "needle"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_not_contains_text",
            doc: Some(&ASSERT_NOT_CONTAINS_TEXT_DOC),
        },
        CoreMethod {
            name: "assertHasText",
            names: &["actual"],
            params: &[
                CoreTy::Nullable(&CoreTy::Text(Qual::Neutral)),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_has_text",
            doc: Some(&ASSERT_HAS_TEXT_DOC),
        },
        CoreMethod {
            name: "assertNoText",
            names: &["actual"],
            params: &[
                CoreTy::Nullable(&CoreTy::Text(Qual::Neutral)),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_no_text",
            doc: Some(&ASSERT_NO_TEXT_DOC),
        },
        CoreMethod {
            name: "assertMatchesInline",
            names: &["actual", "expected"],
            params: &[
                CoreTy::Mixed,
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_matches_inline",
            doc: Some(&ASSERT_MATCHES_INLINE_DOC),
        },
        CoreMethod {
            name: "assertThrows",
            names: &["body", "expected"],
            params: &[
                CoreTy::CallableSig(&[], &CoreTy::Mixed),
                CoreTy::ClassName(Qual::Neutral),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_throws",
            doc: Some(&ASSERT_THROWS_DOC),
        },
        CoreMethod {
            name: "assertDoesNotThrow",
            names: &["body"],
            params: &[
                CoreTy::CallableSig(&[], &CoreTy::Mixed),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_does_not_throw",
            doc: Some(&ASSERT_DOES_NOT_THROW_DOC),
        },
        CoreMethod {
            name: "expectFailure",
            names: &["body"],
            params: &[CoreTy::CallableSig(&[], &CoreTy::Mixed)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_expect_failure",
            doc: Some(&EXPECT_FAILURE_DOC),
        },
        CoreMethod {
            name: "advance",
            names: &["by"],
            params: &[CoreTy::Instance(crate::time::DURATION_NAME)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_advance",
            doc: Some(&ADVANCE_DOC),
        },
        CoreMethod {
            name: "serverUrl",
            names: &[],
            params: &[],
            defaults: &[],
            // `Qual::Neutral` and nullable: the text is the runner's own — the
            // scheme it chose and the port the operating system handed it — so
            // nothing a peer wrote is in it, and a context no listener was
            // armed for has no address rather than an empty one.
            return_ty: CoreTy::Nullable(&CoreTy::Text(Qual::Neutral)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_server_url",
            doc: Some(&SERVER_URL_DOC),
        },
        CoreMethod {
            name: "answerCli",
            names: &["answers"],
            // A sink for `answerSocket`'s reason: the answers are what the
            // subject's prompts read, so they are the test's own text.
            params: &[CoreTy::Array(&CoreTy::Text(Qual::Sink))],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_answer_cli",
            doc: Some(&SCRIPT_ANSWERS_DOC),
        },
        CoreMethod {
            name: "request",
            names: &["method", "path"],
            // The path is `Qual::Neutral` and not a sink: what it selects is a
            // row of a table compiled from the program's own `#[Route]`
            // declarations, so nothing it says becomes an instruction, and the
            // answer — a status and the bytes the program wrote — carries none
            // of the argument's qualifier back out.
            params: &[
                CoreTy::Enum(crate::router::METHOD_NAME),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(REQUEST_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Instance(RESPONSE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_request",
            doc: Some(&REQUEST_DOC),
        },
        CoreMethod {
            name: "run",
            names: &["arguments"],
            // `Qual::Neutral`, as a request's path is: the words select a row of
            // the program's own compiled command table, and the result carries
            // only what the program wrote.
            params: &[
                CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
                CoreTy::Options(run::RUN_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Instance(run::RUN_RESULT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_run",
            doc: Some(&run::RUN_DOC),
        },
        CoreMethod {
            name: "logs",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(records::LOG_RECORD_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_logs",
            doc: Some(&records::LOGS_DOC),
        },
        CoreMethod {
            name: "sentMail",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(records::SENT_MAIL_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_sent_mail",
            doc: Some(&records::SENT_MAIL_DOC),
        },
        CoreMethod {
            name: "pushedJobs",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(records::PUSHED_JOB_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_pushed_jobs",
            doc: Some(&records::PUSHED_JOBS_DOC),
        },
        CoreMethod {
            name: "answerMail",
            names: &["reply"],
            // `Qual::Sink` for `answerHttp`'s reason: the reply decides what the program's sends
            // meet, so it is the test's own text.
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Options(records::ANSWER_MAIL),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_answer_mail",
            doc: Some(&records::ANSWER_MAIL_DOC),
        },
        CoreMethod {
            name: "answerHttp",
            names: &["url", "status"],
            // `Qual::Sink`, which is the mark that refuses a `tainted` argument
            // and says why: this text decides which of the program's outbound
            // calls are answered, so a URL that came from outside would be
            // outside input choosing which calls a test lets through.
            // `Core\Http::allowUrl` is still the one door through
            // `rule:security/outbound-url-is-a-sink` — nothing here connects to
            // the URL it is given, and a call that matches a row is answered
            // without resolving anything.
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Uint,
                CoreTy::Options(ANSWER),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_answer_http",
            doc: Some(&ANSWER_HTTP_DOC),
        },
        CoreMethod {
            name: "tlsSession",
            names: &[],
            params: &[CoreTy::Options(TLS_SESSION)],
            defaults: &[],
            return_ty: CoreTy::Instance(crate::http::TLS_INFO_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_tls_session",
            doc: Some(&TLS_SESSION_DOC),
        },
        CoreMethod {
            name: "sentHttp",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(SENT_REQUEST_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_sent_http",
            doc: Some(&SENT_HTTP_DOC),
        },
        CoreMethod {
            name: "answerSocket",
            names: &["url", "frames"],
            // `Qual::Sink` for the URL, as `answerHttp`'s is and for its
            // reason. Each frame is a sink ([`PEER_FRAME`]), which refuses a
            // `tainted` element: what a scripted peer says is the test's own
            // text, and a script written out of outside input would be outside
            // input deciding what the subject reads.
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Array(&PEER_FRAME),
                CoreTy::Options(PEER),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_answer_socket",
            doc: Some(&ANSWER_SOCKET_DOC),
        },
        CoreMethod {
            name: "sentSocket",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(crate::socket::MESSAGE_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_sent_socket",
            doc: Some(&SENT_SOCKET_DOC),
        },
        CoreMethod {
            name: "answerProcess",
            names: &["path"],
            // `Qual::Sink` for `answerHttp`'s reason: this text decides which of
            // the program's commands are answered, so it is the test's own.
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Options(commands::ANSWER_PROCESS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_answer_process",
            doc: Some(&commands::ANSWER_PROCESS_DOC),
        },
        CoreMethod {
            name: "sentCli",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(commands::SENT_COMMAND_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_sent_cli",
            doc: Some(&commands::SENT_CLI_DOC),
        },
        CoreMethod {
            name: "double",
            names: &["answers"],
            // `rule:types/object-top`'s erased form, which every shape type is a
            // subtype of, because the constraint this parameter really carries
            // cannot be spelled as a type at all: what the shape's fields have
            // to match is the *interface the call site wrote*, which no
            // registry row can name. The checker's own refusals are what
            // enforce it (`rule:testing/doubles`), and they read the type
            // argument and the shape together where the call is written.
            params: &[CoreTy::Object],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_double",
            doc: Some(&DOUBLE_DOC),
        },
        CoreMethod {
            name: "partial",
            names: &["real", "answers"],
            // `$real` is the written type itself, so a partial of a `Clock` may
            // only delegate to something that already is one — the whole of
            // what makes the un-overridden half safe to forward.
            params: &[CoreTy::Written("T"), CoreTy::Object],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_partial",
            doc: Some(&PARTIAL_DOC),
        },
        CoreMethod {
            name: "assertCalled",
            names: &["double", "method"],
            // `rule:types/object-top`'s erased form again, and for
            // [`nvs_core_test_double`]'s reason one step on: what this position
            // really takes is a *double*, which is a class no program can name
            // and no row can therefore write. The helper's own refusal is what
            // enforces it, reading the call record every double carries.
            params: &[CoreTy::Object, CoreTy::MethodRef, CoreTy::Options(CALLED)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_called",
            doc: Some(&ASSERT_CALLED_DOC),
        },
        CoreMethod {
            name: "assertNeverCalled",
            names: &["double", "method"],
            params: &[CoreTy::Object, CoreTy::MethodRef, CoreTy::Options(MESSAGE)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_never_called",
            doc: Some(&ASSERT_NEVER_CALLED_DOC),
        },
        CoreMethod {
            name: "assertCompletes",
            names: &["body", "settings"],
            // The body is `CoreTy::CallableSig` rather than a bare `Callable`
            // for [`registry`]'s reason: a `Core` callback states the signature
            // it is called with, and this one is called with nothing and its
            // answer is dropped. `assertThrows` above declares the same pair.
            params: &[
                CoreTy::CallableSig(&[], &CoreTy::Mixed),
                CoreTy::Shape(WITHIN),
                CoreTy::Options(MESSAGE),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_assert_completes",
            doc: Some(&ASSERT_COMPLETES_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Test\Response`'s fully-qualified name, written once for the same
/// reason [`NAME`] is.
pub(crate) const RESPONSE_NAME: &str = r"Core\Test\Response";

/// What one in-process request answered with — `rule:testing/in-process-request`.
///
/// A `Core`-owned instance rather than an `rule:types/object-top` shape, which is the one
/// place this surface departs from `rule:testing/in-process-request`'s worked example's `$rs->status`. A
/// shape would be the smaller surface, and `await`'s record is the
/// precedent for spelling a result as one; what decides it the other way is
/// that there is no registry spelling for a *returned* shape at all —
/// [`CoreTy::Shape`] is a parameter's arms, flattened at the call site into one
/// ABI argument per field, and a shape value crosses back only from a
/// construct the checker types itself (`nvs_types::expr::isolate`). Inventing
/// one for a single member would put a second shape-typing path in
/// `nvs-types` beside the one that already exists, which is a larger change
/// than the accessors below, and `Core\Script\ExitReport` is the shape a
/// `Core`-owned result already takes here.
///
/// **Its readers are the request side's, read from the other end.** `header`
/// joins repeated lines with `, ` as `Core\Request::header` does, `headers`
/// answers `Core\Request::headers`' shape, and `json`/`jsonAs<T>` carry
/// `Core\Request`'s `{maximumDepth?}` bag and its errors, so one spelling reads a
/// request and the answer to it. `Set-Cookie` is the one field a response
/// carries that a request never does, and it is read the way
/// `Core\Http\Response` reads it: `header` refuses it, because two cookies
/// joined parse as neither, and `cookies` is the reader for it.
///
/// **Nothing on it is `tainted`**: every byte is what the program under test
/// wrote, which is its own output and not the peer's input.
/// `rule:security/tainted-qualifier`'s qualifier travels with what arrived, and
/// nothing that arrived reaches this without the program having put it there.
///
/// **What it spends:** one copy of the answer's header lines per test request,
/// grouped by name in [`HEADERS_SLOT`], beside the body the response already
/// held. Test-only: no served request builds one.
///
/// The in-process request, as the thing one answers with — a class beside
/// `Core\Test` for the reason `Core\Script\ExitReport` sits beside
/// `Core\Script`, and [`crate::test`]'s own doc on it owns why it is a
/// `Core`-owned instance rather than a shape.
// rank: 470
pub(crate) const RESPONSE: CoreClass = CoreClass {
    properties: &[],
    name: RESPONSE_NAME,
    doc: Some(&RESPONSE_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "status",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_response_status",
            doc: Some(&RESPONSE_STATUS_DOC),
        },
        CoreMethod {
            name: "body",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_body",
            doc: Some(&RESPONSE_BODY_DOC),
        },
        CoreMethod {
            name: "bytes",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_bytes",
            doc: Some(&RESPONSE_BYTES_DOC),
        },
        CoreMethod {
            name: "header",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_header",
            doc: Some(&RESPONSE_HEADER_DOC),
        },
        CoreMethod {
            name: "headers",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&RESPONSE_HEADER_LINES),
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_headers",
            doc: Some(&RESPONSE_HEADERS_DOC),
        },
        CoreMethod {
            name: "cookies",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_cookies",
            doc: Some(&RESPONSE_COOKIES_DOC),
        },
        CoreMethod {
            name: "json",
            names: &[],
            params: &[CoreTy::Options(crate::json::DECODE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Mixed,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_response_json",
            doc: Some(&RESPONSE_JSON_DOC),
        },
        CoreMethod {
            name: "jsonAs",
            names: &[],
            params: &[CoreTy::Options(crate::json::DECODE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_response_json_as",
            doc: Some(&RESPONSE_JSON_AS_DOC),
        },
        CoreMethod {
            name: "html",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(crate::xml::NODE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_response_html",
            doc: Some(&RESPONSE_HTML_DOC),
        },
        CoreMethod {
            name: "error",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_response_error",
            doc: Some(&RESPONSE_ERROR_DOC),
        },
    ],
    slots: &["status", "body", "headers", "text", "error"],
    constants: &[],
};

/// `array<string>` — the lines of one header name in `headers()`'s answer, and
/// so the element type of that member's own `array<…>`.
const RESPONSE_HEADER_LINES: CoreTy = CoreTy::Array(&CoreTy::Str);

/// `Core\Test\Response`'s class card — `rule:core-api/reference-card`.
const RESPONSE_CARD: ClassDoc = ClassDoc {
    short: "The answer to one request that `Core\\Test::request` sent to your own program. \
            `status()` returns the status code, `header()` and `headers()` return the headers, \
            `cookies()` returns the cookies the program set, and `body()`, `bytes()`, `json()`, \
            `jsonAs()` and `html()` return the body. `error()` returns the error that stopped a failed \
            request. You cannot create one yourself.",
};

/// [`RESPONSE`]'s first slot: the status the program declared, or `200`.
const STATUS_SLOT: usize = 0;
/// [`RESPONSE`]'s second slot: the bytes the program wrote, as a `bytes`.
///
/// Not a `string`, because a route may answer with `Core\Response::sendBytes` or
/// `::sendFile`, and a test of such a route still reads its status, its
/// headers and, through `bytes`, its body. The readers that return text
/// ([`body_text`]) check the bytes.
const BODY_SLOT: usize = 1;
/// [`RESPONSE`]'s third slot: the answer's header lines, keyed by the
/// lower-cased name, each a list of lines in the order the answer carries them
/// — `Core\Http\Response`'s header slot's shape, so that class's readers
/// ([`crate::http::field_lines`]) read this one too.
const HEADERS_SLOT: usize = 2;
/// [`RESPONSE`]'s fourth slot: [`BODY_SLOT`]'s bytes as a `string`, once
/// [`nvs_core_test_response_body`] has checked them, and `null` before that.
///
/// The `string` is the body slot's own allocation retagged, so the cache costs
/// one string reference per response and no copy of the body. It is released
/// with the response's other slots. A body that is not UTF-8 never fills it,
/// so every `body()` call on one throws the same error.
const TEXT_SLOT: usize = 3;
/// [`RESPONSE`]'s fifth slot: the error that ended a failed request, as
/// `Class: message`, and `null` for a request that did not fail.
///
/// A `string` and not the error object: that object belongs to the request's
/// isolate, and nothing of it crosses into the test's
/// (`rule:testing/in-process-request`).
const ERROR_SLOT: usize = 4;

/// `Core\Test\SentRequest`'s fully-qualified name, written once for the same
/// reason [`NAME`] is.
pub(crate) const SENT_REQUEST_NAME: &str = r"Core\Test\SentRequest";

/// One outbound call the program made while the answer table was armed —
/// `rule:testing/an-outbound-call-is-answered-from-a-table`.
///
/// **Nothing on it is `tainted`, which is the asymmetry with every member of a
/// reply**: what these four read back is text the program under test authored
/// — the verb its own row named, the URL it composed, the headers it wrote —
/// and `rule:security/tainted-qualifier`'s qualifier answers where a value came
/// from. Marking a sent request `tainted` would say it arrived from outside,
/// which would make a test launder its own subject's output to assert on it.
///
/// A `Core`-owned instance for [`RESPONSE`]'s reason, and readonly for a second
/// one: a record of what was sent is a fact about a call that has already been
/// made, so there is nothing on it a program could sensibly write.
///
/// `rule:testing/an-outbound-call-is-answered-from-a-table`'s record of one
/// outbound call, beside `Core\Test` for the reason the response above is:
/// what a test asserts on is a `Core`-owned instance, and this one is
/// readonly because the call it describes has already been made.
// rank: 480
pub(crate) const SENT_REQUEST: CoreClass = CoreClass {
    properties: &[],
    name: SENT_REQUEST_NAME,
    doc: Some(&SENT_REQUEST_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "method",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Enum(crate::router::METHOD_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_test_sent_method",
            doc: Some(&SENT_METHOD_DOC),
        },
        CoreMethod {
            name: "url",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_sent_url",
            doc: Some(&SENT_URL_DOC),
        },
        CoreMethod {
            name: "header",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_sent_header",
            doc: Some(&SENT_HEADER_DOC),
        },
        CoreMethod {
            name: "body",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Clean(
                "A test's own program wrote this text, and the test reads it back.",
            ),
            symbol: "nvs_core_test_sent_body",
            doc: Some(&SENT_BODY_DOC),
        },
    ],
    slots: &["method", "url", "headers", "body"],
    constants: &[],
};

/// `Core\Test\SentRequest`'s class card — `rule:core-api/reference-card`.
const SENT_REQUEST_CARD: ClassDoc = ClassDoc {
    short: "One HTTP request your program sent to a fake web service in a test. \
            `Core\\Test::sentHttp` returns a list of them. `method()`, `url()`, `header()` and \
            `body()` return what the program sent. You cannot create one yourself.",
};

/// [`SENT_REQUEST`]'s first slot: the [`crate::router::METHOD`] ordinal of the
/// verb the call carried.
const SENT_METHOD_SLOT: usize = 0;
/// [`SENT_REQUEST`]'s second slot: the URL as the program wrote it.
const SENT_URL_SLOT: usize = 1;
/// [`SENT_REQUEST`]'s third slot: the headers, keyed by a lower-cased name.
///
/// A slot with no member of its own name, which [`SENT_REQUEST`]'s roster is
/// the reason for: a header map is read one name at a time, and handing the
/// whole array back would be a second reading of the same slot that a test
/// could iterate in an order the request never had.
const SENT_HEADERS_SLOT: usize = 2;
/// [`SENT_REQUEST`]'s fourth slot: the bytes the call carried.
const SENT_BODY_SLOT: usize = 3;

/// `Core\Test::advance`'s reference card — `rule:core-api/reference-card`.
const ADVANCE_DOC: MethodDoc = MethodDoc {
    short: "Moves the clock that `#[Test(at: ...)]` fixed forward by `$by`. A test of something \
            that expires can then check the time after it expires, without waiting.",
    params: &[ParamDoc {
        name: "by",
        desc: "How far to move the clock. A negative duration moves it back.",
        shape: &[],
    }],
    ret: "Nothing. The next `Core\\Time::now()` returns the moved time.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The running test has no `at:`, so there is no fixed clock to move. The real \
                   clock of the computer is never moved.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The moved time is outside the range a clock can show, about the years -9999 to \
                   9999. The clock does not move.",
        },
    ],
};

/// `Core\Test::serverUrl`'s reference card — `rule:core-api/reference-card`.
const SERVER_URL_DOC: MethodDoc = MethodDoc {
    short: "Returns the address of the test server that a `#[Test(server: true)]` test starts. \
            The server runs on this computer, on a free port. Use it when a test needs a real \
            network connection.",
    params: &[],
    ret: "An address such as `http://127.0.0.1:52341`, with no `/` at the end, so you can add a \
          path directly. The result is `null` everywhere else, which includes a test without \
          `server: true` and a program started with `nvs run`.",
    errors: &[],
};

/// `Core\Test::answerCli`'s reference card — `rule:core-api/reference-card`.
const SCRIPT_ANSWERS_DOC: MethodDoc = MethodDoc {
    short: "Sets the answers to the next questions your program asks with `Core\\Cli`, such \
            as `Core\\Cli::confirm`. Such a question is called a prompt. Each prompt uses the \
            next answer in the list, and the terminal is not read.",
    params: &[ParamDoc {
        name: "answers",
        desc: "One answer per prompt, in the order the program asks. Write what a person would \
               type, without the line ending. `Core\\Cli::select` reads the number of a choice, \
               and `Core\\Cli::confirm` reads `y` or `n`.",
        shape: &[],
    }],
    ret: "Nothing. A second call adds its answers to the end of the list. When the list is \
          empty, a prompt returns the `default` you gave it. A prompt with no `default` throws \
          `Core\\Cli\\NotInteractive`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "When the call runs in a server, such as in a request, a connection, a scheduled \
               task or a queued job. There is one exception for server code: a request that a \
               test sends with `Core\\Test::request` may call it. A package that calls it outside \
               `nvs test` gets this error too. A package here is a namespace with its own line in \
               the `[grants]` table of `package.toml`.",
    }],
};

/// `Core\Test::request`'s reference card — `rule:core-api/reference-card`.
const REQUEST_DOC: MethodDoc = MethodDoc {
    short: "Sends one request to your own program and returns the response. It opens no network \
            connection. The request goes through the same route table and the same code as a \
            real request.",
    params: &[
        ParamDoc {
            name: "method",
            desc: "The HTTP method of the request, such as `Core\\Http\\Method::Get`.",
            shape: &[],
        },
        ParamDoc {
            name: "path",
            desc: "The path of the request, such as `/orders/7`. A `?` and the text after it \
                   are the query string.",
            shape: &[],
        },
        ParamDoc {
            name: "headers",
            desc: "The headers of the request, with the header name as the key. If the request has \
                   a body and you give no `content-length`, `request` adds it with the length of \
                   the body.",
            shape: &[],
        },
        ParamDoc {
            name: "body",
            desc: "The body of the request, as a `string`, as `bytes` or as a `Core\\Http\\Part`. \
                   It is sent without a change. `contentType` sets its media type. If you give no \
                   body, the request has no body. An empty string is a body of length 0. Only one \
                   of `body`, `json`, `form` and `multipart` may be given. A call with two of them \
                   does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "mount",
            desc: "The mount: the start of the URL path where the server runs this program, such \
                   as `/shop`. `Core\\Request::mount()` returns it. `Core\\Router::url` adds it in \
                   front of each link. The default is `\"\"`, which means the root.",
            shape: &[],
        },
        ParamDoc {
            name: "captures",
            desc: "The values in `mount` for `{1}`, `{2}` and so on, in order. The path of a \
                   mount in `nvs.toml` can have such parts, as in `/shops/{1}`. To test it for \
                   the shop `acme`, give both `mount: \"/shops/acme\"` and `captures: [\"acme\"]`. \
                   `Core\\Request::mount()->captures()` returns this list. The default is an \
                   empty list. You need `mount` to give `captures`.",
            shape: &[],
        },
        ParamDoc {
            name: "cookies",
            desc: "The cookies the request sends, with the cookie name as the key, such as \
                   `[\"sid\" => \"abc\"]`. `Core\\Request::cookie()` reads them. Each call sends \
                   only the cookies you give it. A `;` in a name or a value throws a \
                   `LogicError`, and so does a `=` in a name.",
            shape: &[],
        },
        ParamDoc {
            name: "clientIp",
            desc: "The address of the client, such as `\"203.0.113.9\"`. \
                   `Core\\Request::clientIp()` returns it. It must be one IPv4 or IPv6 address, \
                   or the call throws a `LogicError`. If you give none, \
                   `Core\\Request::clientIp()` returns `null`.",
            shape: &[],
        },
        ParamDoc {
            name: "scheme",
            desc: "`\"http\"` or `\"https\"`. `Core\\Request::scheme()` returns it. Any other \
                   value throws a `LogicError`. The default is `\"http\"`.",
            shape: &[],
        },
        ParamDoc {
            name: "json",
            desc: "The value to send as `application/json`. `Core\\Request::json()` reads it. \
                   A `null` value sends the JSON document `null`.",
            shape: &[],
        },
        ParamDoc {
            name: "form",
            desc: "The fields to send as `application/x-www-form-urlencoded`, with the field name \
                   as the key. `Core\\Request::formField()` reads them.",
            shape: &[],
        },
        ParamDoc {
            name: "contentType",
            desc: "The media type of `body`, sent as the `Content-Type` header. Giving it without \
                   `body` does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "multipart",
            desc: "The parts to send as `multipart/form-data`, with the field name as the key. A \
                   `string` is a form field, and a `Core\\Http\\Part` is a file. \
                   `Core\\Request::files()` reads the files.",
            shape: &[],
        },
        ParamDoc {
            name: "mountName",
            desc: "The `name` of the mount the request came through, such as `\"shop\"`. \
                   `Core\\Request::mount()->name()` returns it. The default is `null`, which is a \
                   mount with no name. You need `mount` to give `mountName`.",
            shape: &[],
        },
    ],
    ret: "A `Core\\Test\\Response`. `status()` returns the status the program set, or `200` if it \
          set none. `body()` returns the text the program wrote. `json()` and `jsonAs()` decode it \
          as JSON. `html()` reads it as an HTML page. `header()`, `headers()` and `cookies()` \
          return the headers and cookies the program set. If no route matches the path, your \
          program still runs, and you get its response. Your program may send a body that is not \
          text, such as a PDF file. Then `body()`, `json()`, `jsonAs()` and `html()` throw an \
          error, and the other methods still work. A `HEAD` request gets no body, the same as from \
          the server. The program may start work with `Core\\Task::runAfterResponse`. `request` \
          then waits until that work ends.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "You give `captures` or `mountName`, and `mount` is `\"\"`. The call also throws \
                   when `captures` is not a list, which is an array with the keys 0, 1, 2 and so \
                   on. The call also throws when `clientIp` is not one IP address, or `scheme` is \
                   not `\"http\"` or `\"https\"`. It also throws when a cookie has a `;` in its \
                   name or value, or a `=` in its name.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "When the call runs outside `nvs test` and `nvs run`. The call also throws \
                   inside a request that `request` sent, because a request cannot send another \
                   request. The error is also thrown when a field name, a file name or a media \
                   type in `multipart` has a `\"` or a control character, such as a line break.",
        },
    ],
};

/// `Core\Test\Response::status`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_STATUS_DOC: MethodDoc = MethodDoc {
    short: "Returns the HTTP status code of the answer to this request.",
    params: &[],
    ret: "The code the program set with `Core\\Response::setStatus`. If the program set no code, \
          the result is `200`. If the program threw an error it did not catch, the result is \
          `500`, the same code the server sends. If the server stops the request before the \
          program runs, the result is the code the server sends, such as `403` or `413`.",
    errors: &[],
};

/// `Core\Test\Response::error`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_ERROR_DOC: MethodDoc = MethodDoc {
    short: "Returns the error that stopped this request, if the program threw one it did not \
            catch.",
    params: &[],
    ret: "The class and the message of the error, as `Class: message`, for example \
          `RuntimeError: the cart is empty`. If the request did not fail, the result is `null`.",
    errors: &[],
};

/// `Core\Test\Response::body`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_BODY_DOC: MethodDoc = MethodDoc {
    short: "Returns the text the program wrote while it answered this request.",
    params: &[],
    ret: "Everything the program wrote with `echo`, in order. If the program wrote nothing, the \
          result is an empty string. If the program threw an error it did not catch, the result \
          is also an empty string. The result is empty for a `HEAD` request too. The server \
          sends no body for a request that threw an error, or for `HEAD`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The body is not valid UTF-8, so it is not a string. `Core\\Response::sendBytes` and \
               `Core\\Response::sendFile` can write such a body. Read it with `bytes()`.",
    }],
};

/// `Core\Test\Response::bytes`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_BYTES_DOC: MethodDoc = MethodDoc {
    short: "Returns the body the program wrote while it answered this request, as `bytes`.",
    params: &[],
    ret: "Every byte of the body, in order. The bytes do not have to be valid UTF-8, so this \
          works for a PDF, an image or a file sent with `Core\\Response::sendFile`. If the \
          program wrote nothing, or threw an error it did not catch, the result is empty `bytes`.",
    errors: &[],
};

/// `Core\Test\Response::header`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_HEADER_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of one header of the answer, by its name.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name of the header. Upper and lower case do not matter, so `Content-Type` and \
               `content-type` are the same header.",
        shape: &[],
    }],
    ret: "The value, exactly as the program set it. The result is `null` when the answer has no \
          header of that name. When the answer has the header on more than one line, the values \
          are joined with `, ` in order. The answer always has a `Content-Type` header. If the \
          program set none, its value is `text/html; charset=utf-8`, the same as the server sends. \
          A request that failed has no headers.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The name is `Set-Cookie`. Two cookies joined into one string are not a cookie, so \
               `cookies()` and `headers()` read that header.",
    }],
};

/// `Core\Test\Response::headers`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_HEADERS_DOC: MethodDoc = MethodDoc {
    short: "Returns every header of the answer, grouped by name.",
    params: &[],
    ret: "An `array<array<string>>`. Each key is a header name in lower case. Its value is a list \
          with one entry for each line of that header, in order. `Set-Cookie` has one line for \
          each cookie. A request that failed returns an empty array.",
    errors: &[],
};

/// `Core\Test\Response::cookies`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_COOKIES_DOC: MethodDoc = MethodDoc {
    short: "Returns the cookies the program set in this answer, by name.",
    params: &[],
    ret: "An `array<string>`. Each key is a cookie name and each value is the cookie value, \
          exactly as the program set it. Nothing is decoded. Attributes such as `Path` and \
          `HttpOnly` are not in the result, and `headers()[\"set-cookie\"]` returns the whole \
          lines. When the program set one name twice, the result has the last value. A cookie \
          that the program deleted is in the result with an empty value. The array is empty \
          when the program set no cookie.",
    errors: &[],
};

/// `Core\Test\Response::json`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_JSON_DOC: MethodDoc = MethodDoc {
    short: "Reads the body of the response as one JSON document and returns the decoded value.",
    params: &[ParamDoc {
        name: "maximumDepth",
        desc: "How deep the document may nest. A single value such as `5` has depth 1. Each array \
               or object around it adds one level, so `[5]` has depth 2. The default is 512, and \
               the value must be from 1 to 1024.",
        shape: &[],
    }],
    ret: "The decoded value, the same as `Core\\Json::decode` returns for the body. A JSON object \
          becomes an array with string keys. Every call decodes the body again and returns the \
          same value.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`maximumDepth` is not from 1 to 1024.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not one whole JSON document, or it nests deeper than `maximumDepth`. \
                   An empty body throws this error too. The `Content-Type` header is not \
                   checked.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is not valid UTF-8, so it is not text.",
        },
    ],
};

/// `Core\Test\Response::html`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_HTML_DOC: MethodDoc = MethodDoc {
    short: "Reads the body of the response as an HTML page and returns its document node. Use \
            `find` and `findAll` on the result to check the elements of the page.",
    params: &[],
    ret: "The same `Core\\Xml\\Node` that `Core\\Html::parse` returns for the body. Broken HTML is \
          repaired and does not throw. Every call reads the body again, so keep the result in a \
          variable when you check more than one element.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "The body is empty. The `Content-Type` header is not checked.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is not valid UTF-8, so it is not text.",
        },
    ],
};

/// `Core\Test\Response::jsonAs`'s reference card — `rule:core-api/reference-card`.
const RESPONSE_JSON_AS_DOC: MethodDoc = MethodDoc {
    short: "Reads the body of the response as one JSON object and returns a new instance of the \
            class `T`. The class needs `#[Core\\Json\\Derive]`. Write `array<T>` to read a JSON \
            array with one object for each element.",
    params: &[ParamDoc {
        name: "maximumDepth",
        desc: "How deep the document may nest. A single value such as `5` has depth 1. Each array \
               or object around it adds one level, so `[5]` has depth 2. The default is 512, and \
               the value must be from 1 to 1024.",
        shape: &[],
    }],
    ret: "A new `T` with its properties read from the body, or one `T` for each element for an \
          `array<T>`. Every call creates new objects.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`T` has no `#[Core\\Json\\Derive]` attribute. Or `maximumDepth` is not from 1 to \
                   1024.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not one whole JSON object, or for an `array<T>`, one whole JSON \
                   array. Or it nests deeper than `maximumDepth`. An \
                   empty body throws this error too. It is also thrown when a field is missing \
                   or has the wrong type. The error's `issues` property is a list with one entry \
                   for each wrong field. Each entry has the `path` of the field and a `message`. \
                   The `Content-Type` header is not checked.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is not valid UTF-8, so it is not text.",
        },
        ErrorDoc {
            error: "RecursionError",
            desc: "The call stack is full when a constructor runs. This happens when a \
                   constructor calls itself many times. It can also happen when `jsonAs` is \
                   called from code that is already deep in recursion. A deep body within \
                   `maximumDepth` does not throw this error.",
        },
    ],
};

/// `Core\Test::answerHttp`'s reference card — `rule:core-api/reference-card`.
const ANSWER_HTTP_DOC: MethodDoc = MethodDoc {
    short: "Gives a fake reply for one URL that your program calls. After the first call to \
            `answerHttp`, `Core\\Http\\Client` makes no network connections. Each \
            call gets the fake reply for its URL. A call to a URL with no fake reply throws a \
            `LogicError`.",
    params: &[
        ParamDoc {
            name: "url",
            desc: "The URL this reply is for. Give the whole URL, or a prefix that ends in `*`. \
                   A prefix matches every URL that starts with the text before the `*`. Each \
                   call's URL is compared with this text, and no host is looked up.",
            shape: &[],
        },
        ParamDoc {
            name: "status",
            desc: "The status code of the reply. It has three digits, from `100` to `999`.",
            shape: &[],
        },
        ParamDoc {
            name: "json",
            desc: "A value that the reply sends as a JSON document. It is written exactly as \
                   `Core\\Json::encode` writes it. The reply has the content type \
                   `application/json`, unless `headers` sets a content type.",
            shape: &[],
        },
        ParamDoc {
            name: "body",
            desc: "The body of a reply that is not JSON. It can be text, or the bytes of a reply \
                   that is not text. Read a body that is not text with \
                   `Core\\Http\\Response::bytes`, because `::text` throws an error for it. Give `body` or `json`, not both.",
            shape: &[],
        },
        ParamDoc {
            name: "headers",
            desc: "The headers of the reply, with the header name as the key. Each value is a \
                   string, or an array of strings. With an array, the reply has that header once \
                   for each string, and `Core\\Http\\Response::headers` returns them as an array. \
                   Upper and lower case do not matter in a header name.",
            shape: &[],
        },
        ParamDoc {
            name: "tls",
            desc: "The TLS session the reply reports. A TLS session is the details of an \
                   encrypted `https://` connection. Build one with `Core\\Test::tlsSession`. \
                   `Core\\Http\\Response::tls` returns it for each request that gets this \
                   reply. \
                   Without it, `tls()` returns `null`.",
            shape: &[],
        },
    ],
    ret: "Nothing. Each call of `answerHttp` adds a reply for its URL, and every request to \
                   that URL gets this reply. A second call with the same URL replaces the first reply. When a \
                   request matches an exact URL and a prefix, it gets the reply of the exact URL. \
                   When it matches several prefixes, it gets the reply of the longest one.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The call gives both `json` and `body`, which are two ways to write one body. It is \
               also thrown when the status is not from `100` to `999`, and when a `tls` session is \
               given for an `http://` URL. A package that calls it outside `nvs test` gets this \
               error too. A package here is a namespace with its own line in the `[grants]` table \
               of `package.toml`. The error is also thrown for a call in a server, such as in a \
                   request, a connection, a \
                   scheduled task or a queued job. There is one exception for server code: a \
                   request that a test sends with `Core\\Test::request` may call it.",
    }],
};

/// `Core\Test::tlsSession`'s reference card — `rule:core-api/reference-card`.
const TLS_SESSION_DOC: MethodDoc = MethodDoc {
    short: "Builds a TLS session for a test. TLS is the encryption that an `https://` connection \
            uses. The result is a `Core\\Http\\TlsInfo` with two real certificates, and no \
            network is used.",
    params: &[
        ParamDoc {
            name: "version",
            desc: "`TLSv1.3` or `TLSv1.2`. The default is `TLSv1.3`.",
            shape: &[],
        },
        ParamDoc {
            name: "cipher",
            desc: "The cipher suite: the set of encryption methods the session uses. Write its \
                   standard name. Only a suite that Novis supports for that version is \
                   allowed. The default is `TLS_AES_128_GCM_SHA256` for TLS 1.3 and \
                   `TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256` for TLS 1.2.",
            shape: &[],
        },
        ParamDoc {
            name: "verified",
            desc: "What `isVerified()` returns. The default is `true`.",
            shape: &[],
        },
        ParamDoc {
            name: "subject",
            desc: "The subject of the server's own certificate, which is called the leaf \
                   certificate. The subject names who the certificate is for. Write it as \
                   `subject()` returns it: `KEY=value` pairs such as \
                   `CN=api.example.com, O=Shop`. `CN` is the common name, usually the host name. \
                   `O` is the organization, and `OU` is a unit of it, such as a department. `C` \
                   is the country code, `ST` the state or province, and `L` the city. The \
                   default is `CN=example.com`.",
            shape: &[],
        },
        ParamDoc {
            name: "issuer",
            desc: "The subject of the certificate authority (CA) that signed the leaf \
                   certificate. `issuer()` returns it. Write it like `subject`. The default is \
                   `CN=Novis Test CA`.",
            shape: &[],
        },
        ParamDoc {
            name: "expiry",
            desc: "The date and time when the leaf certificate expires. It is kept in whole \
                   seconds. The default is 90 days after `Core\\Time::now()`. A test that sets \
                   its clock to a fixed time gets the same default every run.",
            shape: &[],
        },
    ],
    ret: "A `Core\\Http\\TlsInfo`. Its `peerChain()` returns two certificates: the leaf \
          certificate, then the CA certificate that signed it. Pass the result to \
          `Core\\Test::answerHttp` as `tls`, and the fake reply reports this session.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "When the version is not `TLSv1.3` or `TLSv1.2`, or Novis does not support the \
               cipher for that version. For a cipher, the message lists the ones it supports. It \
               is also thrown when a subject or issuer is not written as `KEY=value` pairs with \
               the keys above, or has a key twice. An expiry before 1950 or after 9999 throws it \
               too. It is also thrown when the call runs in a server, such as in a request, a \
               connection, a scheduled task or a queued job. There is one exception: a request \
               that a test sends with `Core\\Test::request` may call it. A package that calls it \
               outside `nvs test` gets this error too. A package here is a namespace with its own \
               line in the `[grants]` table of `package.toml`. Your own program can call \
               `tlsSession` directly outside `nvs test`. If it saves `Core\\Test::tlsSession` in a \
               variable and calls that variable, the call throws this error.",
    }],
};

/// The error of a `sent*` member that a package calls ([`from_the_application`]).
const PACKAGE_CALL: ErrorDoc = ErrorDoc {
    error: "LogicError",
    desc: "A package calls it outside `nvs test`. A package here is a namespace with its own line \
           in the `[grants]` table of `package.toml`.",
};

/// `Core\Test::sentHttp`'s reference card — `rule:core-api/reference-card`.
const SENT_HTTP_DOC: MethodDoc = MethodDoc {
    short: "Returns every HTTP request the program sent after the first `Core\\Test::answerHttp` \
            call. The oldest request comes first.",
    params: &[],
    ret: "One `Core\\Test\\SentRequest` for each request, in the order the program sent them. \
          The list is empty when the program sent nothing. Nothing in a request is `tainted` \
          (data from outside the program), because the program wrote all of it. A `secret` value is a value the program must keep \
          hidden, such as a password. If the program sent one, it is plain text here, so a test \
          can compare it.",
    errors: &[PACKAGE_CALL],
};

/// `Core\Test::answerSocket`'s reference card — `rule:core-api/reference-card`.
const ANSWER_SOCKET_DOC: MethodDoc = MethodDoc {
    short: "Sets a fake WebSocket server for one URL, or for every URL that starts with the \
                   same text. The fake server is called the peer. A socket your program opens to \
            a matching URL connects to it. The socket receives the peer's messages in order, and \
            then the peer closes it. After the first call, `Core\\Http\\Client` makes no network \
            connections. A socket to a URL with no peer throws a `LogicError`, and so does an \
            HTTP request to a URL with no fake reply from `Core\\Test::answerHttp`.",
    params: &[
        ParamDoc {
            name: "url",
            desc: "The URL this peer is for. Give the whole URL, or a prefix that ends in `*`. \
                   A prefix matches every URL that starts with the text before the `*`. The URL \
                   given to `Core\\Http\\Client::openSocket` is compared with this text, and no \
                   host is looked up. `openSocket` still throws an error for a URL whose scheme \
                   is not `ws` or `wss`.",
            shape: &[],
        },
        ParamDoc {
            name: "frames",
            desc: "The messages the peer sends, in order. A `string` \
                   is a text message, and `bytes` is a binary message. The socket's `send` and \
                   `sendBytes` methods write the same two kinds. After the last message, \
                   `receive` returns `null`, which means the peer closed the socket.",
            shape: &[],
        },
        ParamDoc {
            name: "protocol",
            desc: "The subprotocol the peer chooses. A subprotocol is a name that both sides \
                   agree on when the socket opens. It must be one of the names your \
                   program gives to `openSocket` in the option `protocols`. If the peer chooses a name that was never offered, \
                   `openSocket` throws an error, as it does with a real server. If you leave it \
                   out, the peer chooses no subprotocol.",
            shape: &[],
        },
    ],
    ret: "Nothing. Every socket opened to the URL \
                   receives all of the peer's messages, from the first one. A second call with the \
                   same URL replaces the first peer. When a socket matches an exact URL and a \
                   prefix, it gets the peer of the exact URL. When it matches several prefixes, it \
                   gets the peer of the longest one.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "When the call runs in a server, such as in a request, a connection, a scheduled \
               task or a queued job. There is one exception for server code: a request that a \
               test sends with `Core\\Test::request` may call it. A package that calls it outside \
               `nvs test` gets this error too. A package here is a namespace with its own line in \
               the `[grants]` table of `package.toml`.",
    }],
};

/// `Core\Test::sentSocket`'s reference card — `rule:core-api/reference-card`.
const SENT_SOCKET_DOC: MethodDoc = MethodDoc {
    short: "Returns every message the program sent over a fake WebSocket, oldest first. Create \
            the fake WebSocket with `Core\\Test::answerSocket`. Messages the program received \
            are not in the list.",
    params: &[],
    ret: "One `Core\\Socket\\Message` for each message, in the order the program sent them. For \
          a message from `send`, `text()` returns the text. For one from `sendBytes`, `bytes()` \
          returns the bytes. The list has the messages of all sockets together, and a message \
          does not say which socket sent it. To test one socket alone, open only that socket in \
          the test.",
    errors: &[PACKAGE_CALL],
};

/// `Core\Test::double`'s reference card — `rule:core-api/reference-card`.
const DOUBLE_DOC: MethodDoc = MethodDoc {
    short: "Creates a test double: a fake `T` built from an object of functions, one for each \
            method. The double **is** a `T`, so you can pass it anywhere a `T` is needed.",
    params: &[ParamDoc {
        name: "answers",
        desc: "One field per method of `T`, with the same name as the method. Each field has the \
               function that runs when that method is called. The function may have fewer \
               parameters than the method. A field for a method that `T` does not declare does \
               not compile. A method of `T` that has no field does not compile either. The \
               exception is a method that has a body in the interface. Without a field, that \
               body runs. With a field, the field's function runs. `T` can extend two \
               interfaces that each declare a method with the same name. If those two methods have \
               a different number of parameters, a double of `T` does not compile.",
        shape: &[],
    }],
    ret: "The double, typed as `T`. It records every call made to it, and \
          `Core\\Test::assertCalled` reads that record later. If one of the functions throws \
          an error, the backtrace of the error shows only classes that you wrote.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`T` declares more methods than one double supports. This limit is fixed, and it \
               is far above the size of the interfaces a test usually replaces.",
    }],
};

/// `Core\Test::partial`'s reference card — `rule:core-api/reference-card`.
const PARTIAL_DOC: MethodDoc = MethodDoc {
    short: "Creates a test double for `T` that runs the functions in `$answers` for the methods \
            they name. Every call to another method goes to `$real`.",
    params: &[
        ParamDoc {
            name: "real",
            desc: "The object that gets the calls to the methods `$answers` does not replace. \
                   Each call reaches `$real` with the same arguments.",
            shape: &[],
        },
        ParamDoc {
            name: "answers",
            desc: "One field for each method you replace, with the same name as the method. A \
                   field for a method that `T` does not declare does not compile. A method you \
                   leave out is allowed, because `$real` handles it. This is not allowed in \
                   `double`.",
            shape: &[],
        },
    ],
    ret: "The partial double, typed as `T`. Every call is recorded, both the calls a function in \
          `$answers` handles and the calls `$real` handles.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`T` declares more methods than one double supports. The limit and the error \
               message are the same as for `double`.",
    }],
};

/// `Core\Test::assertCalled`'s reference card — `rule:core-api/reference-card`.
const ASSERT_CALLED_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$method` was called on `$double`. Run your code first, and then call this \
            check. It reads the list of calls that the double recorded.",
    params: &[
        ParamDoc {
            name: "double",
            desc: "The test double to check. `Core\\Test::double` or `Core\\Test::partial` creates \
                   one.",
            shape: &[],
        },
        ParamDoc {
            name: "method",
            desc: "The method, written as `Mailer::send`. The compiler checks the name. If you \
                   rename the method and not the test, the test does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "times",
            desc: "The exact number of calls you expect. If you leave it out, any number above \
                   zero passes.",
            shape: &[],
        },
        ParamDoc {
            name: "with",
            desc: "The arguments that one of the recorded calls must have. They are compared the \
                   way `Core\\Test::assertEquals` compares. If you leave it out, the arguments \
                   are not checked. A `secret` value here does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message, as on every other \
                   check.",
            shape: &[],
        },
    ],
    ret: "Nothing. The call throws an error if the method was not called, or was called a \
          different number of times or with different arguments.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "The record does not contain the call that the options describe. The message \
                   names the method, what you expected, and every call in the record. An \
                   argument for a `secret` parameter is shown as `«redacted»`.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`$double` is an ordinary object, not a test double, so it has no list of calls. \
                   The error is also thrown when `with` compares two objects of different classes.",
        },
    ],
};

/// `Core\Test::assertNeverCalled`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NEVER_CALLED_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$method` was never called on `$double`. It is the opposite of \
            `assertCalled`, and it reads the same list of calls.",
    params: &[
        ParamDoc {
            name: "double",
            desc: "The test double to check. `Core\\Test::double` or `Core\\Test::partial` creates \
                   one.",
            shape: &[],
        },
        ParamDoc {
            name: "method",
            desc: "The method, written as `Mailer::purge`. The compiler checks the name.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message, as on every other \
                   check.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "The method was called. The message shows the first recorded call and the \
                   total number of calls. An argument for a `secret` parameter is shown as \
                   `«redacted»`.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`$double` is an ordinary object, not a test double, so it has no list of calls.",
        },
    ],
};

/// `Core\Test::assertCompletes`'s reference card — `rule:core-api/reference-card`. The budget
/// is `rule:testing/task-tree-and-virtual-clock`'s.
const ASSERT_COMPLETES_DOC: MethodDoc = MethodDoc {
    short: "Moves the test's clock forward by `$settings.within`, runs `$body`, and checks that \
            no task it started is still running. The real time is never read. A budget of many \
            seconds takes microseconds, and every run gives the same result.",
    params: &[
        ParamDoc {
            name: "body",
            desc: "The work to run. It is called once, on the test's own task. Its return value \
                   is ignored.",
            shape: &[],
        },
        ParamDoc {
            name: "settings",
            desc: "The time budget. You must always give it, because no default duration fits \
                   every caller.",
            shape: &[ShapeKeyDoc {
                key: "within",
                ty: "Core\\Time\\Duration",
                desc: "How far the test's clock moves before `$body` runs. A retry, a backoff \
                       or a timeout inside `$body` then does not wait. `Core\\Test::advance` \
                       moves the same clock. The move stays: after this call, the test reads \
                       the moved clock.",
            }],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message, as on every other \
                   check.",
            shape: &[],
        },
    ],
    ret: "Nothing. If `$body` returns while a task it started is still running, the call throws \
          an error that names the budget. The check runs when `$body` returns.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "`$body` returned while a task it started was still running. The message gives \
                   the number of tasks and the `within` value they had.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "The test has no `at:`, so there is no fixed clock to move. \
                   `Core\\Test::advance` throws the same error for the same reason.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The moved clock is outside the range an `Instant` can have. \
                   `Core\\Test::advance` throws the same error.",
        },
    ],
};

/// `Core\Test\SentRequest::method`'s reference card — `rule:core-api/reference-card`.
const SENT_METHOD_DOC: MethodDoc = MethodDoc {
    short: "Returns the HTTP method of this request.",
    params: &[],
    ret: "A `Core\\Http\\Method` case. A request sent with `Core\\Http\\Client::get` returns \
          `Core\\Http\\Method::Get`, a request sent with `Core\\Http\\Client::post` returns \
          `Core\\Http\\Method::Post`, and the other methods work the same way.",
    errors: &[],
};

/// `Core\Test\SentRequest::url`'s reference card — `rule:core-api/reference-card`.
const SENT_URL_DOC: MethodDoc = MethodDoc {
    short: "Returns the URL of this request, exactly as the program wrote it.",
    params: &[],
    ret: "The whole URL, with its path and query string. It is not the pattern you gave to \
          `Core\\Test::answerHttp`, so a test can check the exact path the program used.",
    errors: &[],
};

/// `Core\Test\SentRequest::header`'s reference card — `rule:core-api/reference-card`.
const SENT_HEADER_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of one header of this request, such as `Authorization` or \
            `Content-Type`.",
    params: &[ParamDoc {
        name: "name",
        desc: "The header name. Upper and lower case letters do not matter, so `authorization` \
               and `Authorization` find the same header.",
        shape: &[],
    }],
    ret: "The header value. If the request has no header with this name, the result is `null`.",
    errors: &[],
};

/// `Core\Test\SentRequest::body`'s reference card — `rule:core-api/reference-card`.
const SENT_BODY_DOC: MethodDoc = MethodDoc {
    short: "Returns the body of this request, such as the JSON document or the form the program \
            sent.",
    params: &[],
    ret: "The body as `bytes`. If the request has no body, the result is empty `bytes`. Use \
          `as string` to read it as text.",
    errors: &[],
};

/// `Core\Test::assertSame`'s reference card — `rule:core-api/reference-card`.
const ASSERT_SAME_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is identical to `$expected`. Numbers, strings and arrays are \
            identical when their values are the same. An object is identical only to itself. A \
            `secret` value does not compile. Write `Core\\Test::assertTrue($a == $b)` instead.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value under test.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The value `$actual` must be identical to. `T` is the type of `$actual`, so \
                   `$expected` must have the same type. Otherwise the call does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "The two values are not identical. The failure is recorded before it is thrown, so \
               a `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertEquals`'s reference card — `rule:core-api/reference-card`.
const ASSERT_EQUALS_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` equals `$expected`. Two objects are compared with \
            `Comparable::compareTo`. Every other value is compared as in `assertSame`. A `secret` \
            value does not compile. Write `Core\\Test::assertTrue($a == $b)` instead.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value under test.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The value `$actual` must equal. `T` is the type of `$actual`, so `$expected` \
                   must have the same type. Otherwise the call does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "The two values are not equal. The failure is recorded before it is thrown, so \
                   a `catch` does not remove it from the test's result.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "The two values are objects of different classes.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "Both are objects of the same class, and the class has no `compareTo` method.",
        },
    ],
};

/// `Core\Test::assertEqualsDeep`'s reference card — `rule:core-api/reference-card`.
const ASSERT_EQUALS_DEEP_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` and `$expected` have the same structure and values. Arrays are \
            compared entry by entry, and objects property by property. A failure shows where the \
            two values first differ. A `secret` value does not compile. Write \
            `Core\\Test::assertTrue($a == $b)` instead. An object with a `secret` property does \
            compile, and a failure shows `«redacted»` for that property.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value under test.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The value `$actual` must match everywhere. `T` is the type of `$actual`, so \
                   `$expected` must have the same type. Otherwise the call does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "The two values differ. The message gives the path to the first difference, \
                   written the way code indexes into `$actual`. The failure is recorded before \
                   it is thrown.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The values are nested more than 64 levels deep.",
        },
    ],
};

/// The `message` option's line on a reference card.
const MESSAGE_PARAM: ParamDoc = ParamDoc {
    name: "message",
    desc: "Your own text, added at the start of the failure message. The default is no text.",
    shape: &[],
};

/// `Core\Test::assertNotSame`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NOT_SAME_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is not identical to `$expected`. It fails when `assertSame` \
            would pass. Numbers, strings and arrays are identical when their values are the same. \
            An object is identical only to itself. A `secret` value does not compile. Write \
            `Core\\Test::assertTrue($a != $b)` instead.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value to check.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The value `$actual` must be different from. `T` is the type of `$actual`, so \
                   `$expected` must have the same type. Otherwise the call does not compile.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "The two values are identical. The failure is recorded before it is thrown, so a \
               `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertNotEquals`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NOT_EQUALS_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` does not equal `$expected`. It fails when `assertEquals` would \
            pass. For two objects, it calls the `compareTo` method of `$actual`. They are equal \
            when the result is `0`. A `secret` value does not compile. Write \
            `Core\\Test::assertTrue($a != $b)` instead.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value to check.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The value `$actual` must be different from. `T` is the type of `$actual`, so \
                   `$expected` must have the same type. Otherwise the call does not compile.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[
        ErrorDoc {
            error: "Core\\Test\\Failure",
            desc: "The two values are equal. The failure is recorded before it is thrown, so a \
                   `catch` does not remove it from the test's result.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "The two values are objects of different classes.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "Both are objects of the same class, and the class has no `compareTo` method.",
        },
    ],
};

/// The parameters of the four ordering members' cards.
const ORDERING_PARAMS: &[ParamDoc] = &[
    ParamDoc {
        name: "actual",
        desc: "The value to check. It is a number, a `bool` or an object of a class that \
               implements `Comparable`. A `secret` value does not compile, because a failure \
               prints it.",
        shape: &[],
    },
    ParamDoc {
        name: "limit",
        desc: "The value to compare `$actual` with. `T` is the type of `$actual`, so `$limit` \
               must have the same type. A value of another type does not compile.",
        shape: &[],
    },
    MESSAGE_PARAM,
];

/// The errors of the four ordering members' cards.
const ORDERING_ERRORS: &[ErrorDoc] = &[
    ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "The check failed. The message gives both values. For an object, it gives the name \
               of the class. The failure is recorded before it is thrown, so a `catch` does not \
               remove it from the test's result.",
    },
    ErrorDoc {
        error: "LogicError",
        desc: "The two values are objects of different classes.",
    },
    ErrorDoc {
        error: "RuntimeError",
        desc: "Both values are in `mixed` variables, and they have no order. Two strings are an \
               example. With the type `string`, the same call does not compile.",
    },
];

/// `Core\Test::assertGreaterThan`'s reference card — `rule:core-api/reference-card`.
const ASSERT_GREATER_THAN_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is greater than `$limit`, as `$actual > $limit` does. Two equal \
            values fail. The check also fails if one value is `NaN`.",
    params: ORDERING_PARAMS,
    ret: "Nothing. The check is recorded as passed.",
    errors: ORDERING_ERRORS,
};

/// `Core\Test::assertGreaterThanOrEqual`'s reference card — `rule:core-api/reference-card`.
const ASSERT_GREATER_THAN_OR_EQUAL_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is greater than `$limit` or equal to it, as `$actual >= $limit` \
            does. The check fails if one value is `NaN`.",
    params: ORDERING_PARAMS,
    ret: "Nothing. The check is recorded as passed.",
    errors: ORDERING_ERRORS,
};

/// `Core\Test::assertLessThan`'s reference card — `rule:core-api/reference-card`.
const ASSERT_LESS_THAN_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is less than `$limit`, as `$actual < $limit` does. Two equal \
            values fail. The check also fails if one value is `NaN`.",
    params: ORDERING_PARAMS,
    ret: "Nothing. The check is recorded as passed.",
    errors: ORDERING_ERRORS,
};

/// `Core\Test::assertLessThanOrEqual`'s reference card — `rule:core-api/reference-card`.
const ASSERT_LESS_THAN_OR_EQUAL_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is less than `$limit` or equal to it, as `$actual <= $limit` \
            does. The check fails if one value is `NaN`.",
    params: ORDERING_PARAMS,
    ret: "Nothing. The check is recorded as passed.",
    errors: ORDERING_ERRORS,
};

/// `Core\Test::assertFalse`'s reference card — `rule:core-api/reference-card`.
const ASSERT_FALSE_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is `false`. The value must be a `bool`, so a call with a \
            number or a string does not compile.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The `bool` to check.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` is `true`. The failure is recorded before it is thrown, so a `catch` \
               does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertNotNull`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NOT_NULL_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is not `null`. Every other value passes, also `0`, `false` and \
            an empty string.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value to check. It can have any type.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed. A variable of type `?string` still has the \
          type `?string` after the call.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` is `null`. The failure is recorded before it is thrown, so a `catch` \
               does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertContainsText`'s reference card — `rule:core-api/reference-card`.
const ASSERT_CONTAINS_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Checks that the string `$actual` contains the string `$needle`. Upper and lower case \
            are different, as in `Core\\Str::contains`. To check an array, use `assertContains`.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The string to find. An empty string makes the check fail.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` does not contain `$needle`, or `$needle` is empty. The failure is \
               recorded before it is thrown, so a `catch` does not remove it from the test's \
               result.",
    }],
};

/// `Core\Test::assertNotContainsText`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NOT_CONTAINS_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Checks that the string `$actual` does not contain the string `$needle`. Upper and \
            lower case are different, as in `Core\\Str::contains`.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The string to search in.",
            shape: &[],
        },
        ParamDoc {
            name: "needle",
            desc: "The string that must not be there. An empty string makes the check fail.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` contains `$needle`, or `$needle` is empty. The message gives the \
               position of the first match. The failure is recorded before it is thrown, so a \
               `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertHasText`'s reference card — `rule:core-api/reference-card`.
const ASSERT_HAS_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` has at least one character that is not whitespace. Every \
            Unicode space counts as whitespace, also the non-breaking space.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The string to check. `null` makes the check fail.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` is `null`, is empty or has only whitespace. The failure is recorded \
               before it is thrown, so a `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertNoText`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NO_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is `null`, is empty or has only whitespace. Every Unicode \
            space counts as whitespace, also the non-breaking space.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The string to check. `null` passes.",
            shape: &[],
        },
        MESSAGE_PARAM,
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` has a character that is not whitespace. The failure is recorded before \
               it is thrown, so a `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertTrue`'s reference card — `rule:core-api/reference-card`.
const ASSERT_TRUE_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$actual` is `true`. The value must be a `bool`, so a call with a \
            number or a string does not compile.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The `bool` to check.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` is `false`. The failure is recorded before it is thrown, so a `catch` \
               does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertNull`'s reference card — `rule:core-api/reference-card`.
const ASSERT_NULL_DOC: MethodDoc = MethodDoc {
    short: "Asserts that `$actual` is `null`. `$actual` is `mixed`, so it can be a value of \
            any type. A `secret` value does not compile. Write \
            `Core\\Test::assertTrue($value == null)` instead.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value under test.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$actual` is not `null`. The failure is recorded before it is thrown, so a \
               `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertCount`'s reference card — `rule:core-api/reference-card`.
const ASSERT_COUNT_DOC: MethodDoc = MethodDoc {
    short: "Asserts that the array `$actual` has exactly `$expected` entries. To check the \
            length of a `string`, assert on `Core\\Str::length`.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The array under test.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The number of entries the array must have.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "The array has a different number of entries. The failure is recorded before it is \
               thrown, so a `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertContains`'s reference card — `rule:core-api/reference-card`.
const ASSERT_CONTAINS_DOC: MethodDoc = MethodDoc {
    short: "Checks that an entry of `$actual` is the same value as `$expected`. It compares as \
            `Core\\Arr::contains` does. To check for a substring, use `assertContainsText`.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The array under test.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The entry the array must contain. Numbers of different types are compared by \
                   their value, so `1` finds `1.0`. An object matches only itself. A `secret` \
                   value does not compile, because a failure prints it.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "No entry of the array is the same value as `$expected`. The failure is recorded before \
               it is thrown, so a `catch` does not remove it from the test's result.",
    }],
};

/// `Core\Test::assertMatchesInline`'s reference card — `rule:core-api/reference-card`.
const ASSERT_MATCHES_INLINE_DOC: MethodDoc = MethodDoc {
    short: "Turns `$actual` into text with `Core\\Debug::render`, and checks that the text is \
            exactly `$expected`. This is an inline snapshot: the expected text is a string in the \
            test itself, not a separate file.",
    params: &[
        ParamDoc {
            name: "actual",
            desc: "The value to check. A `secret` property inside it is shown as `[redacted]`, so \
                   a snapshot never puts a secret into your source code. Any other `secret` value \
                   does not compile.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The text you expect. `nvs test --update` writes the current text into your test \
                   file for you. The command changes only this string in the file.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "The rendering is different from `$expected`. The failure message shows both. The \
               failure is recorded before it is thrown, so a `catch` does not remove it from the \
               test's result.",
    }],
};

/// `Core\Test::assertThrows`'s reference card — `rule:core-api/reference-card`.
const ASSERT_THROWS_DOC: MethodDoc = MethodDoc {
    short: "Runs `$body` and asserts that it throws `$expected` or a subclass of it. The error \
            it throws is caught here, so only a failed assertion reaches the caller.",
    params: &[
        ParamDoc {
            name: "body",
            desc: "The function to run. A value it returns is ignored.",
            shape: &[],
        },
        ParamDoc {
            name: "expected",
            desc: "The full class name, as `ParseError::class` gives it. The thrown class \
                   matches if it is this class or extends it.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed. A `FATAL` error or an exit inside `$body` is \
          not caught, and it is not changed. A check that fails inside `$body` still counts as \
          a failure of its own.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$body` returned without throwing, or it threw a class that is not `$expected`. \
               The message names the class it threw and the message of that error. The failure \
               is recorded before it is thrown.",
    }],
};

/// `Core\Test::assertDoesNotThrow`'s reference card — `rule:core-api/reference-card`.
const ASSERT_DOES_NOT_THROW_DOC: MethodDoc = MethodDoc {
    short: "Runs `$body` and checks that it returns without throwing an error. A test with no \
            check fails, and this call counts as a check. An error from `$body` is caught, so \
            only the failure of this check reaches the caller.",
    params: &[
        ParamDoc {
            name: "body",
            desc: "The function to run. A value it returns is ignored.",
            shape: &[],
        },
        ParamDoc {
            name: "message",
            desc: "Your own text, added at the start of the failure message. The default is no \
                   text.",
            shape: &[],
        },
    ],
    ret: "Nothing. The check is recorded as passed. A `FATAL` error or an exit inside `$body` is \
          not caught, and it is not changed.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "`$body` threw an error. A check that failed inside `$body` counts too, and it \
               still counts as a failure of its own. The failure message includes the error's message. \
               The failure is recorded before it is thrown.",
    }],
};

/// `Core\Test::expectFailure`'s reference card — `rule:core-api/reference-card`.
const EXPECT_FAILURE_DOC: MethodDoc = MethodDoc {
    short: "Runs `$body` and checks that a check inside it failed. Those failures then no \
            longer count against the test. Use it to test a check you wrote yourself.",
    params: &[ParamDoc {
        name: "body",
        desc: "The function to run. A failed check counts even when `$body` catches the \
               `Core\\Test\\Failure` itself.",
        shape: &[],
    }],
    ret: "Nothing. The failed checks inside `$body` are removed from the test's result, and \
          the `Core\\Test\\Failure` it threw is caught. The checks that passed still count.",
    errors: &[ErrorDoc {
        error: "Core\\Test\\Failure",
        desc: "No check inside `$body` failed. This failure is recorded before it is thrown, so \
               a `catch` does not remove it from the test's result.",
    }],
};

nvs_runtime::nvs_helper! {
    /// `Core\Test::advance(Duration $by): void` — `rule:testing/determinism-declared-on-the-test`'s mutator for
    /// the clock `#[Test(at: …)]` fixed, and the only thing in the language
    /// that moves one.
    ///
    /// **A `LogicError` and not a fatal when no clock is fixed**, because it is
    /// a call written in the wrong place — a test that forgot its `at:`, or a
    /// helper reached from outside a test at all — and
    /// `LogicError` is the class for exactly that. The alternative worth naming
    /// is answering silently, which is worse than either: a test that advanced
    /// a clock nothing had frozen would then assert against the host's, and
    /// pass or fail by how long the suite happened to take.
    ///
    /// The clock itself lives on [`nvs_runtime::Ctx`] and the isolate is what
    /// scopes it, so advancing it here cannot be observed by any other test —
    /// `rule:testing/isolate-per-test` gives each one its own context, and this writes only to that.
    ///
    /// **Both refusals open on the same prefix**, which is the shape
    /// `Core\Time\DateTime::parse` already uses and which matters twice here. A reader
    /// catching either is catching "the clock did not move", one member having
    /// one thing it can be asked to do and two ways of being unable to; and the
    /// coverage gate in `crates/nvs-stdlib/tests/conformance_coverage.rs` keys
    /// a site on the literal stem before its first hole, so one case discharges
    /// both — which it has to, the second refusal needing a fixed clock to
    /// reach and a `.nvst` case never being inside a `#[Test]`.
    fn nvs_core_test_advance(ctx, args: [1]) {
        let by = crate::time::nanos_of(args, 0, "advance")?;
        let Some(nanos) = ctx.fixed_clock() else {
            let why = "this test declared no `at:`, so it has no fixed clock to advance";
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!("Core\\Test::advance(): {why}"),
            ));
        };
        let moved = nanos + i128::from(by);
        if crate::time::instant_at_nanos(moved).is_none() {
            let why = "the advanced clock lies outside the range an `Instant` can hold, about \
                       ±9999 years";
            return Err(Fault::thrown(format!("Core\\Test::advance(): {why}")));
        }
        ctx.set_fixed_clock(moved);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertCompletes(callable $body, { within: Duration }, { message?: string }): void`
    /// — `rule:testing/task-tree-and-virtual-clock`'s budget, spent against the virtual clock.
    ///
    /// **The clock moves before `$body` runs**, which is the ordering that
    /// makes the member worth having: a retry, a backoff or a timeout inside
    /// the body measures itself against a clock that has already been granted
    /// the budget, so it elapses at once instead of waiting out the seconds it
    /// describes. Moving it afterwards would leave the body running against
    /// the clock it started on and the advance with nothing to affect. The
    /// move is `Core\Test::advance`'s, down to the range check, so a test
    /// mixing the two members is moving one clock.
    ///
    /// **What "still running" means is read the way the runner reads it** —
    /// `nvs_host::children_still_running` against a count taken before the
    /// call, so a task the test spawned earlier is not charged to this body and
    /// one the body left behind is. `rule:testing/task-tree-and-virtual-clock`
    /// is the same fact at the test's own boundary, and a body whose children
    /// were all awaited is out of the tree by the time it returns.
    ///
    /// A `$body` that threw is not this member's failure: the [`Fault`] goes
    /// back up as it would from any other frame, so the test reports the throw
    /// rather than a budget it never reached.
    fn nvs_core_test_assert_completes(ctx, args: [3]) {
        let within = crate::time::nanos_of(args, WITHIN_ARG, "assertCompletes")?;
        let Some(nanos) = ctx.fixed_clock() else {
            let why = "this test declared no `at:`, so it has no fixed clock to spend `within` \
                       against";
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!("Core\\Test::assertCompletes(): {why}"),
            ));
        };
        let moved = nanos + i128::from(within);
        if crate::time::instant_at_nanos(moved).is_none() {
            let why = "the advanced clock lies outside the range an `Instant` can hold, about \
                       ±9999 years";
            return Err(Fault::thrown(format!("Core\\Test::assertCompletes(): {why}")));
        }
        ctx.set_fixed_clock(moved);
        let before = nvs_host::children_still_running();
        let answered = nvs_runtime::call_callable(ctx, args[BODY_ARG], &[])?;
        #[expect(
            unsafe_code,
            reason = "`call_callable` hands back a value the caller owns, and this one is \
                      never handed on"
        )]
        let answered = unsafe { nvs_runtime::OwnedValue::from_raw(answered) };
        drop(answered);
        let left = nvs_host::children_still_running().saturating_sub(before);
        if left > 0 {
            let budget = nvs_syntax::duration::render(within);
            let detail = format!(
                "`$body` returned with {left} task(s) of its own still running, after the \
                 {budget} `within` named"
            );
            return Err(failed(
                ctx,
                "assertCompletes",
                &detail,
                args[COMPLETES_MESSAGE_ARG],
            ));
        }
        Ok(held(ctx, "assertCompletes"))
    }
}

/// The `array<string>` a scripted flow is written as, copied out line by line.
///
/// Owned `String`s for [`crate::process`]'s `argv_of` reason: the queue outlives
/// this call, and a slot's `Value` is borrowed from the caller's array rather
/// than retained.
///
/// # Errors
///
/// A [`Fault::fatal`] for an element that is not text — unreachable from
/// source, since the row declares `array<string>` and `E0401` refuses anything
/// else a phase earlier. [`crate::str::room_for_copies`]'s, a `FATAL` past the
/// memory limit.
fn lines_of(value: Value, member: &str) -> Result<Vec<String>, Fault> {
    let array = value.array_ptr().ok_or_else(|| {
        // Unreachable from source: the row declares `array<string>` here, so
        // `E0401` refuses any other argument a phase before this runs.
        Fault::fatal(format!(
            "{member} expected an `array`, got tag {}",
            value.tag_byte()
        ))
    })?;
    let lengths = crate::str::Elements::of(array).map(|line| crate::str::octets_len(&line));
    let mut lines = crate::str::room_for_copies(lengths, member)?;
    for element in crate::str::Elements::of(array) {
        let line = element.as_text().ok_or_else(|| {
            // Unreachable from source, for the element as for the array: the
            // declared `array<string>` is what `E0401` checks, so a non-text
            // element never reaches this crate.
            Fault::fatal(format!(
                "{member} expected a `string` in its list, got tag {}",
                element.tag_byte()
            ))
        })?;
        lines.push(line.to_owned());
    }
    Ok(lines)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::answerCli(array<string> $answers): void` — `rule:tooling/a-prompt-is-a-core-member`
    /// 's last paragraph, which is the whole of what makes an interactive
    /// flow assertable: prompts drain a queue the test supplied rather than
    /// reading a terminal.
    ///
    /// **One member for all five prompts, and it names none of them.** The
    /// queue is drained in `nvs_stdlib::cli`'s `ask_terminal`, which every
    /// prompt already goes through, so `ask`, `confirm`, `select`,
    /// `selectMany` and `askSecret` gain this at once and a sixth prompt would
    /// gain it by construction. A per-member spelling — `answerAsk`,
    /// `answerSelect` — would make the test say which member asked, which is
    /// exactly the coupling to the subject's internals a test should not have.
    ///
    /// **Why it lives here rather than on `Core\Cli`.** Scripting an answer is
    /// something a *test* does to its subject, and `Core\Cli`'s own members are
    /// what the subject calls; a filler on `Core\Cli` would be a way for
    /// production code to answer its own prompts, which is a door `rule:tooling/a-prompt-is-a-core-member`
    /// has no reason to open. The state is on `nvs_runtime::Ctx` beside the
    /// fixed clock, and `rule:testing/isolate-per-test`'s per-test isolate is what scopes it —
    /// that field's docs are the home of both decisions.
    ///
    /// **A call in work a server runs throws, and so does a package's**
    /// ([`may_replace_the_world`]). A test and a CLI program may call it.
    /// Argument 0 is the prepared word.
    fn nvs_core_test_answer_cli(ctx, args: [2]) {
        let member = "Core\\Test::answerCli";
        may_replace_the_world(ctx, args[0], member)?;
        let answers = lines_of(args[1], member)?;
        // The queue at most doubles its room when it grows.
        let queued = ctx.scripted_answers_left() + answers.len();
        let room = queued.saturating_mul(2 * size_of::<String>());
        nvs_runtime::affordable(Some(room), member)?;
        ctx.script_answers(answers);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::serverUrl(): ?string` — `rule:testing/in-process-request`'s second mechanism,
    /// as the one thing a test can observe of it.
    ///
    /// **`null` rather than a throw for a context with no listener**, which is
    /// the opposite of the choice `advance` made one member up, and the
    /// difference is what the two answer. A clock that was never fixed cannot
    /// be advanced *at all*, so there is nothing to hand back and the mistake
    /// is worth naming; an address is an ordinary optional reading, and a `null`
    /// is what lets the member be asked from anywhere — which is what makes its
    /// conformance cases readings rather than three spellings of one refusal.
    /// The positive half needs a listener, so `nvs_cli::runner`'s own
    /// `a_test_with_server_true_gets_an_ephemeral_listener` is where it is
    /// asserted; no `.nvst` case is ever inside a `#[Test]`.
    ///
    /// Nothing here binds anything: the socket was bound on the parent's side,
    /// before this isolate existed, and what crossed is the text
    /// (`nvs_runtime::Ctx::test_server`).
    fn nvs_core_test_server_url(ctx, args: [0]) {
        let _ = args;
        match ctx.test_server() {
            Some(url) => Ok(Value::text(url)),
            None => Ok(Value::null()),
        }
    }
}

/// The members of `Core\Test` that only a test and the application's own code
/// may call. Each is on `crate::registry::PREPARED_MEMBERS`, and the checker
/// hands it the application's word through `crate::cap::takes_application`.
///
/// `sentMail`, `pushedJobs` and `answerMail` are not here: they read the
/// records of `nvs test` alone.
pub(crate) const APPLICATION_MEMBERS: &[&str] = &[
    "answerCli",
    "answerHttp",
    "answerProcess",
    "answerSocket",
    "sentCli",
    "sentHttp",
    "sentSocket",
    "tlsSession",
];

/// The check each `answer*` member and `tlsSession` run first:
/// [`not_in_a_server`], then [`from_the_application`].
///
/// # Errors
///
/// Those of the two checks.
fn may_replace_the_world(ctx: &Ctx, word: Value, member: &str) -> Result<(), Fault> {
    not_in_a_server(ctx, member)?;
    from_the_application(ctx, word, member)
}

/// The check that a member of [`APPLICATION_MEMBERS`] is called by a test or
/// by the application's own code. `word` is the member's prepared argument 0.
///
/// The table of answers belongs to the whole program. A package that could
/// fill it under `nvs run` would stop the application's own requests and read
/// their tokens (`rule:testing/an-outbound-call-is-answered-from-a-table`). A
/// method reference has no word, so it throws wherever it was written.
/// **What it spends:** one pointer test and one integer compare per call.
///
/// # Errors
///
/// A `LogicError` naming `member`, for a call without the word outside
/// `nvs test`.
fn from_the_application(ctx: &Ctx, word: Value, member: &str) -> Result<(), Fault> {
    if ctx.test_records().is_some() || word.as_int() == Some(crate::config::PREPARED_APPLICATION) {
        return Ok(());
    }
    // A case is a test, so no case can reach this:
    // `the_members_that_replace_the_outside_world_throw_in_a_served_request` asserts it.
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "Outside `nvs test`, only the application's own code may call `{member}`. A package \
             and a method reference may not."
        ),
    ))
}

/// The check that no server runs a call that replaces the outside world. Each
/// such member replaces something the outside world gives a program, so
/// each throws in work a server runs: a request, a connection, a scheduled
/// fire and a job. A test left in a served program then cannot fake the
/// replies of a payment provider in production.
///
/// A context `nvs test` armed with its records
/// (`nvs_runtime::Ctx::test_records`) passes whatever its kind, so a test's
/// own request may call them. A CLI program passes too: every example and
/// attack that calls a host runs under `nvs run` and answers itself from the
/// table. **What it spends:** one pointer test and one load per call, on
/// members no request path calls.
///
/// # Errors
///
/// A `LogicError` naming `member`, in a request, a connection, a scheduled
/// fire or a job outside `nvs test`.
fn not_in_a_server(ctx: &nvs_runtime::Ctx, member: &str) -> Result<(), Fault> {
    use nvs_runtime::RunKind;
    if ctx.test_records().is_some()
        || matches!(
            ctx.run_kind(),
            RunKind::Command | RunKind::Isolate | RunKind::Test
        )
    {
        return Ok(());
    }
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "`{member}` works only in a test or a command-line program. A server does not run it."
        ),
    ))
}

/// The widest status a status line can carry, and the narrowest.
///
/// Three digits is what the wire has room for, and nothing narrower is the
/// bound: a test of a client's behaviour over a status no registry names is a
/// test worth writing, while `0` and `1000` are answers no origin can send and
/// so are refusals rather than fixtures.
const STATUS_FLOOR: u64 = 100;
/// See [`STATUS_FLOOR`].
const STATUS_CEILING: u64 = 999;

/// The `content-type` an answer written from `json` declares for itself.
const JSON_CONTENT_TYPE: &str = "application/json";

/// A registered answer's `headers` bag, as the field lines a reply carries:
/// names lower-cased, and one entry per line rather than per name.
///
/// The lower-casing happens here and not in [`crate::http::headers_of`], which
/// reads the *request* half of the same shape and keeps the names the program
/// wrote. What this adds beyond that walk is [`ANSWER_HEADER`]'s second arm: a
/// value that is itself a list registers that name's lines in order, which is
/// the only way a table can say what a reply that repeated a field said.
///
/// # Errors
///
/// A [`Fault::fatal`] for a bag, an entry or a line that is not what
/// [`ANSWER`] declares — all of them refused by `E0401` a phase earlier, so
/// none is reachable from source. [`crate::str::room_for_copies`]'s, a `FATAL`
/// past the memory limit.
fn answer_headers_of(bag: Value, member: &str) -> Result<Vec<(String, String)>, Fault> {
    let mistyped = |what: &str, value: Value| {
        Fault::fatal(format!(
            "{member} expected {what} for `headers`, got tag {}",
            value.tag_byte()
        ))
    };
    let array = bag.array_ptr().ok_or_else(|| mistyped("an `array`", bag))?;
    // One entry per line, and each has a copy of its name.
    let lengths = crate::str::Entries::of(array).flat_map(|(name, held)| {
        let name = name.as_bytes().len();
        let list = held.array_ptr();
        let alone = list.is_none().then_some(held);
        let lines = list
            .into_iter()
            .flat_map(|list| crate::str::Elements::of(list));
        alone
            .into_iter()
            .chain(lines)
            .map(move |line| name + crate::str::octets_len(&line))
    });
    let mut headers = crate::str::room_for_copies(lengths, member)?;
    let array = crate::arr::borrowed(array);
    let mut from = 0_usize;
    while let Some(slot) = array.next_slot(from) {
        from = slot + 1;
        let key = array
            .key_at(slot)
            .expect("next_slot only names live entries");
        // An array key is `int|string` and neither can be invalid UTF-8, for
        // the reasons `Core\Str::replaceAll`'s own cursor states in full.
        let name = std::str::from_utf8(key.as_bytes())
            .map_err(|_| Fault::fatal(format!("{member} found a header name that is not text")))?
            .to_ascii_lowercase();
        let held = array
            .value_at(slot)
            .expect("next_slot only names live entries");
        if let Some(line) = held.as_text() {
            headers.push((name, line.to_owned()));
            continue;
        }
        let lines = held
            .array_ptr()
            .ok_or_else(|| mistyped("a `string` or an `array<string>`", held))?;
        let lines = crate::arr::borrowed(lines);
        let mut at = 0_usize;
        while let Some(inner) = lines.next_slot(at) {
            at = inner + 1;
            let line = lines
                .value_at(inner)
                .expect("next_slot only names live entries");
            let line = line.as_text().ok_or_else(|| mistyped("a `string`", line))?;
            headers.push((name.clone(), line.to_owned()));
        }
    }
    Ok(headers)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::answerHttp(string $url, uint $status, {json?, body?, headers?, tls?}): void`
    /// — `rule:testing/an-outbound-call-is-answered-from-a-table`, and the
    /// switch that takes a test off the network.
    ///
    /// **The first call is what arms the table**, and everything after it is
    /// one more row: there is no member that turns faking *on* without
    /// registering an answer, because the all-or-nothing rule is about what a
    /// call that matches no row does, and a table with no rows in it would then
    /// make every outbound call in the test a refusal it never asked for.
    ///
    /// **A call in work a server runs throws, and so does a package's**
    /// ([`may_replace_the_world`]). Argument 0 is the prepared word. A call
    /// answered from here opens no socket, resolves no name and asks no
    /// capability, so in a served program the table would give replies no host
    /// sent. A test and a CLI program, such as an example, may call it.
    ///
    /// **`{ json: null }` is an answer whose body is the JSON document `null`**,
    /// and omitting `json` is no body at all: the option admits `null`, so it
    /// omits as the never-written marker
    /// (`rule:core-api/omission-is-not-a-written-null`) and the two arrive
    /// under different tags rather than as one argument.
    fn nvs_core_test_answer_http(ctx, args: [7]) {
        let member = "Core\\Test::answerHttp";
        may_replace_the_world(ctx, args[0], member)?;
        let args = &args[1..];
        let url = args[0].as_text().ok_or_else(|| {
            // Unreachable from source: the row's first parameter is
            // `CoreTy::Text`, so `E0401` refuses anything else a phase earlier.
            Fault::fatal(format!("{member} expected a `string` URL, got tag {}", args[0].tag_byte()))
        })?;
        let status = args[1].as_uint().ok_or_else(|| {
            // Unreachable from source, for the row's `CoreTy::Uint` and the
            // same reason as the URL above.
            Fault::fatal(format!("{member} expected a `uint` status, got tag {}", args[1].tag_byte()))
        })?;
        if !(STATUS_FLOOR..=STATUS_CEILING).contains(&status) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}(): a status line carries three digits, so an answer's status is \
                     between {STATUS_FLOOR} and {STATUS_CEILING}, and this one is {status}"
                ),
            ));
        }

        let written = matches!(args[3].tag(), Some(Tag::Str | Tag::Bytes));
        let encoded = if matches!(args[2].tag(), Some(Tag::Unset)) {
            None
        } else {
            Some(crate::json::written(ctx, args[2], member)?)
        };
        if written && encoded.is_some() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}(): `json` and `body` are two spellings of one body, so an answer \
                     names one of them"
                ),
            ));
        }

        let tls = if matches!(args[5].tag(), Some(Tag::Null)) {
            None
        } else {
            Some(crate::http::answered_tls(args[5], member)?)
        };
        if tls.is_some()
            && url
                .get(..7)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"))
        {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}(): {url} is a plain `http` URL, and a reply over plain `http` has \
                     no TLS session to report"
                ),
            ));
        }

        let mut headers = answer_headers_of(args[4], member)?;
        let body = match encoded {
            Some(document) => {
                if !headers.iter().any(|(name, _)| name == "content-type") {
                    headers.push(("content-type".to_owned(), JSON_CONTENT_TYPE.to_owned()));
                }
                document.into_bytes()
            }
            None => {
                let octets = args[3]
                    .as_bytes()
                    .or_else(|| args[3].as_text().map(str::as_bytes))
                    .unwrap_or_default();
                crate::http::copy_of(octets, member)?
            }
        };
        let url = crate::http::text_copy_of(url, member)?;

        ctx.faked_http_mut().answer(nvs_runtime::HttpAnswer {
            url,
            status: u16::try_from(status).unwrap_or(u16::MAX),
            headers,
            body,
            tls,
        });
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::tlsSession({version?, cipher?, verified?, subject?, issuer?, expiry?}):
    /// Core\Http\TlsInfo` — a TLS session a test describes, for the reply
    /// `Core\Test::answerHttp`'s `tls` option makes report it
    /// (`rule:testing/an-outbound-call-is-answered-from-a-table`).
    ///
    /// `nvs_host::tls::described` checks the version and the suite and issues
    /// the chain; this reads the options and fills the two defaults that need
    /// the test's own clock, so a `#[Test(at: …)]` gets the same expiry every
    /// run.
    ///
    /// **A call in work a server runs throws, and so does a package's**
    /// ([`may_replace_the_world`]). Argument 0 is the prepared word. A
    /// `TlsInfo` a served program can forge is one a log or a check might
    /// trust.
    ///
    /// # Errors
    ///
    /// A `LogicError` carrying `described`'s sentence, or
    /// [`may_replace_the_world`]'s.
    fn nvs_core_test_tls_session(ctx, args: [7]) {
        let member = "Core\\Test::tlsSession";
        may_replace_the_world(ctx, args[0], member)?;
        let args = &args[1..];
        let now = crate::time::wall_clock(ctx).ok_or_else(|| {
            // Unreachable from source: `Core\Test::advance` refuses to store a
            // reading outside the representable range.
            Fault::fatal(format!("{member} read a fixed clock no instant names"))
        })?;
        // An instant the platform's clock type cannot name throws, as a bad
        // argument does.
        let system_time = |at: jiff::Timestamp| {
            std::time::SystemTime::try_from(at)
                .map_err(|why| Fault::thrown_as(ThrownClass::Logic, format!("{member}(): {why}")))
        };
        let now = system_time(now)?;
        let expiry = if matches!(args[5].tag(), Some(Tag::Null)) {
            now + DEFAULT_TLS_LIFETIME
        } else {
            system_time(crate::time::instant_of(args, 5, member)?)?
        };
        let description = nvs_host::tls::Description {
            version: args[0].as_text(),
            cipher: args[1].as_text(),
            subject: args[3].as_text().unwrap_or(DEFAULT_TLS_SUBJECT),
            issuer: args[4].as_text().unwrap_or(DEFAULT_TLS_ISSUER),
            expiry,
            now,
        };
        let session = nvs_host::tls::described(&description)
            .map_err(|why| Fault::thrown_as(ThrownClass::Logic, format!("{member}(): {why}")))?;
        let verified = args[2].as_bool().unwrap_or(true);
        Ok(crate::http::tls_info_of(&session, verified))
    }
}

/// A scripted peer's `frames` list, as the payloads it plays.
///
/// # Errors
///
/// A [`Fault::fatal`] for a list or an element that is not what [`PEER_FRAME`]
/// declares, both refused by `E0401` a phase earlier and so unreachable from
/// source. [`crate::str::room_for_copies`]'s, a `FATAL` past the memory limit.
fn peer_frames_of(list: Value, member: &str) -> Result<Vec<nvs_runtime::SocketFrame>, Fault> {
    let mistyped = |what: &str, value: Value| {
        Fault::fatal(format!(
            "{member} expected {what} for `frames`, got tag {}",
            value.tag_byte()
        ))
    };
    let array = list
        .array_ptr()
        .ok_or_else(|| mistyped("an `array`", list))?;
    let lengths = crate::str::Elements::of(array).map(|frame| crate::str::octets_len(&frame));
    let mut frames = crate::str::room_for_copies(lengths, member)?;
    for held in crate::str::Elements::of(array) {
        // `bytes` before `string`, because the two tags are distinct and the
        // octets of a binary frame are not text this has to decide about: what
        // the element was written as is what the peer sends.
        if let Some(octets) = held.as_bytes() {
            frames.push(nvs_runtime::SocketFrame::Bytes(octets.to_vec()));
            continue;
        }
        let text = held
            .as_text()
            .ok_or_else(|| mistyped("a `string` or `bytes`", held))?;
        frames.push(nvs_runtime::SocketFrame::Text(text.to_owned()));
    }
    Ok(frames)
}

/// One scripted or sent frame, as the `Core\Socket\Message` both halves of RFC
/// 6455 answer in: `topic` and `value` are `null`, which is what a frame off a
/// wire fills them with.
fn frame_message(frame: &nvs_runtime::SocketFrame) -> Value {
    let (text, bytes) = match frame {
        nvs_runtime::SocketFrame::Text(payload) => (Value::text(payload), Value::null()),
        nvs_runtime::SocketFrame::Bytes(payload) => (
            Value::null(),
            Value::bytes(nvs_runtime::NvsStr::new(payload)),
        ),
    };
    crate::instance::build(
        &crate::socket::MESSAGE,
        [Value::null(), text, bytes, Value::null()],
    )
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::answerSocket(string $url, array<string|bytes> $frames, {protocol?}): void`
    /// — `rule:testing/an-outbound-socket-is-answered-by-a-scripted-peer`, and
    /// the same switch `Core\Test::answerHttp` throws.
    ///
    /// **One switch and not two**: a test that scripts a peer has taken itself
    /// off the network for calls as well, because the all-or-nothing rule is
    /// about what an outbound anything that matches no row does, and a table
    /// armed for one half only would let the other half reach a host.
    ///
    /// **A call in work a server runs throws, and so does a package's**
    /// ([`may_replace_the_world`]). Argument 0 is the prepared word.
    fn nvs_core_test_answer_socket(ctx, args: [4]) {
        let member = "Core\\Test::answerSocket";
        may_replace_the_world(ctx, args[0], member)?;
        let args = &args[1..];
        let url = args[0].as_text().ok_or_else(|| {
            // Unreachable from source: the row's first parameter is
            // `CoreTy::Text`, so `E0401` refuses anything else a phase earlier.
            Fault::fatal(format!(
                "{member} expected a `string` URL, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        let frames = peer_frames_of(args[1], member)?;
        let protocol = args[2]
            .as_text()
            .map(|text| crate::http::text_copy_of(text, member))
            .transpose()?;
        let url = crate::http::text_copy_of(url, member)?;
        ctx.faked_http_mut().answer_socket(nvs_runtime::SocketAnswer {
            url,
            protocol,
            frames,
        });
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::sentSocket(): array<Core\Socket\Message>` — every frame the
    /// program wrote to a scripted peer, oldest first.
    ///
    /// **The messages are built here rather than held as values**, which is
    /// [`nvs_core_test_sent_http`]'s reason one shape over: a frame that is
    /// never asked about costs its own octets and nothing else, and no
    /// reference to a `Core`-owned instance is held across the calls between a
    /// send and the assertion about it.
    ///
    /// A package's call throws ([`from_the_application`]). Argument 0 is the
    /// prepared word.
    fn nvs_core_test_sent_socket(ctx, args: [1]) {
        from_the_application(ctx, args[0], "Core\\Test::sentSocket")?;
        let mut out = nvs_runtime::NvsArray::new();
        for frame in ctx.faked_http().sent_frames() {
            out.append(frame_message(frame));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::sentHttp(): array<Core\Test\SentRequest>` — what the program
    /// sent while the table answered it, oldest first.
    ///
    /// **The records are built here rather than held as values**, which is what
    /// keeps `nvs_runtime::AnswerTable` plain data: a request that is never
    /// asked about costs a `String` and two `Vec`s, and no reference to a
    /// `Core`-owned instance is held across the calls between one send and the
    /// assertion about it.
    ///
    /// A package's call throws ([`from_the_application`]). Argument 0 is the
    /// prepared word.
    fn nvs_core_test_sent_http(ctx, args: [1]) {
        from_the_application(ctx, args[0], "Core\\Test::sentHttp")?;
        let mut out = nvs_runtime::NvsArray::new();
        for sent in ctx.faked_http().sent() {
            let mut headers = nvs_runtime::NvsArray::new();
            for (name, value) in &sent.headers {
                headers.set(
                    nvs_runtime::NvsStr::new(name.as_bytes()),
                    Value::text(value),
                );
            }
            let ordinal = crate::router::method_case(&sent.verb).ok_or_else(|| {
                // Unreachable from source: the verb was written by the
                // `Core\Http\Client` row that recorded the call, and every one
                // of those is a case of this roster.
                Fault::fatal(format!(
                    "Core\\Test::sentHttp found a verb `Core\\Http\\Method` does not name: {}",
                    sent.verb
                ))
            })?;
            out.append(crate::instance::build(
                &SENT_REQUEST,
                [
                    Value::int(ordinal),
                    Value::text(&sent.url),
                    Value::array(headers),
                    Value::bytes(nvs_runtime::NvsStr::new(&sent.body)),
                ],
            ));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentRequest::method(): Core\Http\Method` — the verb the call
    /// carried, as the case the member that made it is named for.
    fn nvs_core_test_sent_method(_ctx, args: [1]) {
        sent_slot(args, SENT_METHOD_SLOT, "method")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentRequest::url(): string` — the URL as the program wrote it.
    fn nvs_core_test_sent_url(_ctx, args: [1]) {
        sent_slot(args, SENT_URL_SLOT, "url")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentRequest::body(): bytes` — the bytes the call carried.
    fn nvs_core_test_sent_body(_ctx, args: [1]) {
        sent_slot(args, SENT_BODY_SLOT, "body")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentRequest::header(string $name): ?string` — one header the
    /// call carried.
    ///
    /// **Case-insensitively, which is what a header name is**: the slot is
    /// keyed by a lower-cased name where the record was written, so the lookup
    /// lower-cases what it is asked and the two cannot disagree. A test
    /// asserting `Authorization` therefore reads the header a subject wrote as
    /// `authorization`, which is the same header and not a second one.
    fn nvs_core_test_sent_header(_ctx, args: [2]) -> Value, owns nvs_runtime::NvsStr, at 1 {
        let receiver = crate::instance::receiver(args[0], &SENT_REQUEST, "header")?;
        let name = args[1].as_text().ok_or_else(|| {
            // Unreachable from source: the row's parameter is `CoreTy::Text`.
            Fault::fatal(format!(
                "Core\\Test\\SentRequest::header expected a `string` name, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        let held = crate::instance::slot(receiver, SENT_HEADERS_SLOT);
        let array = held.array_ptr().ok_or_else(|| {
            // Unreachable from source: the slot is written by `sentHttp` above
            // and holds the array it built there.
            Fault::fatal(
                "Core\\Test\\SentRequest::header found a record it cannot read".to_owned(),
            )
        })?;
        let array = crate::arr::borrowed(array);
        let name = crate::http::lowered_name(name, r"Core\Test\SentRequest::header")?;
        let Some(value) = array.get(name.as_bytes()) else {
            return Ok(Value::null());
        };
        #[expect(
            unsafe_code,
            reason = "`NvsArray::get` borrows the entry's reference from the receiver's own \
                      slot, which is live for the length of the call, and this value is being \
                      handed to the caller — which is exactly `OwnedValue::retained`'s \
                      obligation"
        )]
        // SAFETY: the receiver owns the entry's reference and outlives this call.
        let value = unsafe { nvs_runtime::OwnedValue::retained(value) };
        Ok(value.into_raw())
    } apply(result, _subject) {
        result
    }
}

/// One [`SENT_REQUEST`] slot, handed to the caller with a reference of its own
/// — [`response_slot`]'s accounting, one class over.
fn sent_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &SENT_REQUEST, member)?;
    let held = crate::instance::slot(receiver, index);
    #[expect(
        unsafe_code,
        reason = "the slot's reference belongs to the receiver, which is live for \
                  the length of the call, and this value is being handed to the \
                  caller — which is exactly `OwnedValue::retained`'s obligation"
    )]
    // SAFETY: the receiver owns the slot's reference and outlives this call.
    let held = unsafe { nvs_runtime::OwnedValue::retained(held) };
    Ok(held.into_raw())
}

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_test_advance" => nvs_core_test_advance::ENTRY,
        "nvs_core_test_assert_completes" => nvs_core_test_assert_completes::ENTRY,
        "nvs_core_test_answer_http" => nvs_core_test_answer_http::ENTRY,
        "nvs_core_test_tls_session" => nvs_core_test_tls_session::ENTRY,
        "nvs_core_test_sent_http" => nvs_core_test_sent_http::ENTRY,
        "nvs_core_test_answer_socket" => nvs_core_test_answer_socket::ENTRY,
        "nvs_core_test_sent_socket" => nvs_core_test_sent_socket::ENTRY,
        "nvs_core_test_sent_method" => nvs_core_test_sent_method::ENTRY,
        "nvs_core_test_sent_url" => nvs_core_test_sent_url::ENTRY,
        "nvs_core_test_sent_header" => return Some(nvs_core_test_sent_header::entry()),
        "nvs_core_test_sent_body" => nvs_core_test_sent_body::ENTRY,
        "nvs_core_test_answer_cli" => nvs_core_test_answer_cli::ENTRY,
        "nvs_core_test_server_url" => nvs_core_test_server_url::ENTRY,
        "nvs_core_test_assert_same" => nvs_core_test_assert_same::ENTRY,
        "nvs_core_test_assert_equals" => nvs_core_test_assert_equals::ENTRY,
        "nvs_core_test_assert_equals_deep" => nvs_core_test_assert_equals_deep::ENTRY,
        "nvs_core_test_assert_not_same" => nvs_core_test_assert_not_same::ENTRY,
        "nvs_core_test_assert_not_equals" => nvs_core_test_assert_not_equals::ENTRY,
        "nvs_core_test_assert_greater_than" => nvs_core_test_assert_greater_than::ENTRY,
        "nvs_core_test_assert_greater_than_or_equal" => {
            nvs_core_test_assert_greater_than_or_equal::ENTRY
        }
        "nvs_core_test_assert_less_than" => nvs_core_test_assert_less_than::ENTRY,
        "nvs_core_test_assert_less_than_or_equal" => nvs_core_test_assert_less_than_or_equal::ENTRY,
        "nvs_core_test_assert_false" => nvs_core_test_assert_false::ENTRY,
        "nvs_core_test_assert_not_null" => nvs_core_test_assert_not_null::ENTRY,
        "nvs_core_test_assert_contains_text" => nvs_core_test_assert_contains_text::ENTRY,
        "nvs_core_test_assert_not_contains_text" => nvs_core_test_assert_not_contains_text::ENTRY,
        "nvs_core_test_assert_has_text" => nvs_core_test_assert_has_text::ENTRY,
        "nvs_core_test_assert_no_text" => nvs_core_test_assert_no_text::ENTRY,
        "nvs_core_test_assert_true" => nvs_core_test_assert_true::ENTRY,
        "nvs_core_test_assert_null" => nvs_core_test_assert_null::ENTRY,
        "nvs_core_test_assert_count" => nvs_core_test_assert_count::ENTRY,
        "nvs_core_test_assert_matches_inline" => nvs_core_test_assert_matches_inline::ENTRY,
        "nvs_core_test_assert_contains" => nvs_core_test_assert_contains::ENTRY,
        "nvs_core_test_assert_throws" => nvs_core_test_assert_throws::ENTRY,
        "nvs_core_test_assert_does_not_throw" => nvs_core_test_assert_does_not_throw::ENTRY,
        "nvs_core_test_expect_failure" => nvs_core_test_expect_failure::ENTRY,
        "nvs_core_test_request" => nvs_core_test_request::ENTRY,
        "nvs_core_test_response_status" => nvs_core_test_response_status::ENTRY,
        "nvs_core_test_response_body" => nvs_core_test_response_body::ENTRY,
        "nvs_core_test_response_bytes" => nvs_core_test_response_bytes::ENTRY,
        "nvs_core_test_response_header" => return Some(nvs_core_test_response_header::entry()),
        "nvs_core_test_response_headers" => nvs_core_test_response_headers::ENTRY,
        "nvs_core_test_response_cookies" => nvs_core_test_response_cookies::ENTRY,
        "nvs_core_test_response_json" => nvs_core_test_response_json::ENTRY,
        "nvs_core_test_response_json_as" => nvs_core_test_response_json_as::ENTRY,
        "nvs_core_test_response_html" => nvs_core_test_response_html::ENTRY,
        "nvs_core_test_response_error" => nvs_core_test_response_error::ENTRY,
        "nvs_core_test_double" => nvs_core_test_double::ENTRY,
        "nvs_core_test_partial" => nvs_core_test_partial::ENTRY,
        "nvs_core_test_assert_called" => nvs_core_test_assert_called::ENTRY,
        "nvs_core_test_assert_never_called" => nvs_core_test_assert_never_called::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// The members
// ============================================================================

/// The wire token one [`crate::router::METHOD`] ordinal spells.
///
/// The reverse of that module's `method_case`, and it reads the same roster
/// rather than a second copy of the eight names: an enum case's own spelling
/// upper-cased *is* the token, which is why there is no table here.
fn verb_of(ordinal: i64) -> Option<String> {
    crate::router::METHOD
        .cases
        .iter()
        .find(|(_, value)| *value == ordinal)
        .map(|(case, _)| case.to_ascii_uppercase())
}

/// The name `Core\Test::request`'s errors start with.
const REQUEST_MEMBER: &str = "Core\\Test::request";

/// The argument slot of `Core\Test::request`'s `headers` option.
const HEADERS_OPTION_SLOT: usize = 2;

/// The request `Core\Test::request`'s `target` and [`REQUEST_OPTIONS`] bag
/// describe, ready to be built into a carrier.
///
/// **A spec rather than a carrier assembled here.** `nvs_runtime::InboundSpec`
/// is what derives `content-type` and `content-length` from a body and what
/// leaves a field line the bag wrote alone; doing either here would be that
/// derivation's second copy, free to disagree with the served one the day
/// either moves.
///
/// Split out from the member so that what the bag becomes is assertable on its
/// own: answering the request wants a compiled unit under test, and what this
/// file owns is the reading of the bag rather than the answering.
///
/// # Errors
///
/// A [`Fault::fatal`] for a `headers` bag that is not `array<string>`, which
/// `E0401` refuses a phase earlier and so is unreachable from source. A
/// `LogicError` for `captures` given without a `mount`, [`captures_of`]'s
/// for `captures` that are not a list, and [`client_ip_of`]'s and
/// [`scheme_of`]'s for a peer no trusted-proxy walk could settle on.
/// [`nvs_runtime::affordable`]'s for a text that does not fit in the memory
/// limit.
fn described(
    ctx: &mut Ctx,
    verb: &str,
    target: &str,
    args: &[Value],
) -> Result<nvs_runtime::InboundSpec, Fault> {
    // Split exactly as the door does: everything after the first `?` is the
    // query, undecoded, and a target with none has an empty one rather than no
    // query at all.
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mount = args[4].as_text().unwrap_or("");
    let name = args[13].as_text();
    let texts = target.len() + mount.len() + name.map_or(0, str::len);
    nvs_runtime::affordable(Some(texts), REQUEST_MEMBER)?;
    let mut spec = nvs_runtime::InboundSpec::new(verb, path);
    spec.set_query(query);
    let (hosts, headers): (Vec<_>, Vec<_>) =
        crate::http::headers_of(args, HEADERS_OPTION_SLOT, REQUEST_MEMBER)?
            .into_iter()
            .partition(|(name, _)| name.eq_ignore_ascii_case("host"));
    // The host is the spec's own field, so `build` writes the one `host` line
    // and the member reads the same value to pick the mount row.
    if let Some((_, host)) = hosts.into_iter().next_back() {
        spec.set_host(host);
    }
    let mut headers: Vec<(String, Vec<u8>)> = headers
        .into_iter()
        .map(|(name, value)| (name, value.into_bytes()))
        .collect();
    spec.set_cookies(cookies_of(&args[6])?);
    spec.set_peer(client_ip_of(&args[7])?, scheme_of(&args[8])?);
    // A body is described only where one was written: a request carrying no
    // body is not one carrying an empty body. `json`, `form` and `multipart`
    // write their own `Content-Type`; a raw `body` is sent under `contentType`
    // alone, and under none without it.
    if let Some((body, content_type)) =
        crate::http::spec_body_of(ctx, args, &REQUEST_BODY_SLOTS, "Core\\Test::request")?
    {
        if let Some(content_type) = content_type {
            // Moved, because its one copy is the one that was asked for.
            headers.push(("content-type".to_owned(), content_type.into_bytes()));
        }
        spec.set_body(body)
            .map_err(|refusal| Fault::thrown(format!("Core\\Test::request(): {refusal}")))?;
    }
    spec.set_headers(headers);
    // The door the request is to have come through, and the root for a bag
    // naming none. Unreachable as anything but text — the option declares
    // `string` and defaults to `""`, so `E0401` refuses the rest a phase
    // earlier — and the path is the mount-stripped one either way, which is
    // what a `#[Route]` is declared against.
    let captures = captures_of(&args[5])?;
    if !captures.is_empty() && mount.is_empty() {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            "Core\\Test::request(): `captures` needs a `mount` — the captures are parts of the \
             prefix a request came in under, and the root has no pattern to capture"
                .to_owned(),
        ));
    }
    if name.is_some() && mount.is_empty() {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            "Core\\Test::request(): `mountName` needs a `mount`. Give the prefix of the mount \
             that has this name"
                .to_owned(),
        ));
    }
    spec.set_mount(mount, captures, name);
    Ok(spec)
}

/// The links to other modules of the row a test request came through
/// (`rule:testing/in-process-request`).
///
/// The row is the one whose prefix is the `mount` key, and `/` for the root.
/// Where rows on several hosts share that prefix, the row with no host is
/// taken first ([`nvs_runtime::inproc::Mounts::links_for`]). Each handler is
/// resolved by `nvs_config::mount::links_of`, which `nvs serve` calls too, so a test gets the link the server gives. A
/// handler that finds no row is left out, and its link throws when it runs. A
/// `mount` no row has gives no table, so every such link throws.
///
/// Cost: one pass over the rows per handler, for each request a test makes.
fn links_through(
    mounts: &nvs_runtime::inproc::Mounts,
    mount: &str,
    host: Option<&str>,
    handlers: &[String],
) -> Option<std::sync::Arc<nvs_runtime::ModuleLinks>> {
    mounts.links_for(mount, host, handlers)
}

/// The `cookies` option as name and value pairs, in the order written.
///
/// # Errors
///
/// A `LogicError` for a `;` in a name or a value and for a `=` in a name. All
/// cookies are one `cookie` line, where a `;` starts the next one, so
/// `["sid" => "a; admin=1"]` would send a cookie the test did not name. Any
/// other byte is sent as it is, because a browser can send it.
///
/// A [`Fault::fatal`] for an argument or a value that is not text,
/// unreachable from source because the option declares `array<string>`.
/// [`crate::str::room_for_copies`]'s, a `FATAL` past the memory limit.
fn cookies_of(value: &Value) -> Result<Vec<(String, String)>, Fault> {
    let Some(array) = value.array_ptr() else {
        return Err(Fault::fatal(format!(
            "Core\\Test::request expected an array for `cookies`, got tag {}",
            value.tag_byte()
        )));
    };
    let lengths = crate::str::Entries::of(array)
        .map(|(name, value)| name.as_bytes().len() + crate::str::octets_len(&value));
    let mut cookies = crate::str::room_for_copies(lengths, REQUEST_MEMBER)?;
    for (name, value) in crate::str::Entries::of(array) {
        // An array key is `int|string`, and neither is invalid UTF-8.
        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
        // Unreachable from source, for the value as for the array: the
        // option declares `array<string>`, so `E0401` refuses an `int`
        // value or an `array<mixed>` a phase before this runs.
        let text = value.as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::request expected a `string` cookie value, got tag {}",
                value.tag_byte()
            ))
        })?;
        if name.contains([';', '=']) || text.contains(';') {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "Core\\Test::request(): the cookie `{name}` has a `;` in its name or its \
                     value, or a `=` in its name, so the request would send another cookie",
                    name = nvs_runtime::quoted(&name)
                ),
            ));
        }
        cookies.push((name, text.to_owned()));
    }
    Ok(cookies)
}

/// The `clientIp` option: one IPv4 or IPv6 address, and `None` where it was
/// omitted (`rule:testing/in-process-request`'s *the peer is stated*).
///
/// # Errors
///
/// A `LogicError` for text that is not one address. The trusted-proxy walk
/// settles on an address or on none, so a host name, a port or a list is a
/// request no server could have produced.
fn client_ip_of(value: &Value) -> Result<Option<std::net::IpAddr>, Fault> {
    let Some(text) = value.as_text() else {
        return Ok(None);
    };
    text.parse().map(Some).map_err(|_| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Test::request(): `clientIp` must be one IPv4 or IPv6 address, and \
                 `{text}` is not one",
                text = nvs_runtime::quoted(text)
            ),
        )
    })
}

/// The `scheme` option, and `http` where it was omitted.
///
/// # Errors
///
/// A `LogicError` for anything but `"http"` and `"https"`, the two schemes a
/// request is served over.
fn scheme_of(value: &Value) -> Result<nvs_runtime::Scheme, Fault> {
    match value.as_text() {
        None | Some("http") => Ok(nvs_runtime::Scheme::Http),
        Some("https") => Ok(nvs_runtime::Scheme::Https),
        Some(other) => Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Test::request(): `scheme` must be \"http\" or \"https\", not `{other}`",
                other = nvs_runtime::quoted(other)
            ),
        )),
    }
}

/// The `captures` option as the list `Core\Request\Mount::captures()` reads
/// back, in order.
///
/// # Errors
///
/// A `LogicError` for an array that is not a list: the captures are positional
/// — `{1}` is the first — so a key would name a position the reader never
/// sees. A [`Fault::fatal`] for an argument or an element that is not text,
/// unreachable from source because the option declares `array<string>`.
/// [`crate::str::room_for_copies`]'s, a `FATAL` past the memory limit.
fn captures_of(value: &Value) -> Result<Vec<String>, Fault> {
    let Some(pointer) = value.array_ptr() else {
        return Err(Fault::fatal(format!(
            "Core\\Test::request expected an array for `captures`, got tag {}",
            value.tag_byte()
        )));
    };
    let array = crate::arr::borrowed(pointer);
    if !crate::arr::is_list(&array) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            "Core\\Test::request(): `captures` must be a list — `{1}` is its first entry, so a \
             key names nothing"
                .to_owned(),
        ));
    }
    let lengths = crate::str::Elements::of(pointer).map(|entry| crate::str::octets_len(&entry));
    let mut captures = crate::str::room_for_copies(lengths, REQUEST_MEMBER)?;
    for entry in crate::str::Elements::of(pointer) {
        // Unreachable from source: the option is `array<string>`, so `E0401`
        // refuses any other element before this runs.
        let text = entry.as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::request expected a `string` capture, got tag {}",
                entry.tag_byte()
            ))
        })?;
        captures.push(text.to_owned());
    }
    Ok(captures)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::request(Core\Http\Method $method, string $path, { headers?: array<string>, body?: string|bytes, mount?: string, captures?: array<string>, cookies?: array<string>, clientIp?: string, scheme?: string }): Core\Test\Response`
    /// — `rule:testing/in-process-request`'s in-process request.
    ///
    /// **Neither the match nor the dispatch happens here.** `rule:routing/matched-once-before-the-handler`'s
    /// match is taken on the far side of `nvs_runtime::inproc`, whose
    /// `Answering::answer` owns why: the table is a compile product of the unit
    /// under test, and a `#[Test]` method's own isolate shares compiled code
    /// with that unit and nothing else, so matching against *this* context's
    /// table would match against nothing. The dispatch is nobody's — `rule:routing/a-match-is-not-invocable`
    /// is why the matched handler is not called from anywhere: routes do
    /// not share a signature, so invoking one would be pre-binding converted
    /// parameters, which is dispatch. What runs is the program's own entry,
    /// exactly as a served request runs it.
    ///
    /// **What the bag carries arrives `tainted`**, which is
    /// `rule:testing/in-process-request`'s second sentence and needs nothing
    /// written here to hold: a field line and a body reach the program through
    /// `Core\Request`'s own members, and those rows declare the qualifier for
    /// every request alike. So a handler that forgets to launder a header fails
    /// its test rather than production, and the test that pins it says nothing
    /// about being synthetic.
    fn nvs_core_test_request(ctx, args: [14]) {
        let ordinal = args[0].as_int().unwrap_or(-1);
        let Some(verb) = verb_of(ordinal) else {
            // Unreachable from source — the parameter is `CoreTy::Enum`, so
            // `E0401` refuses anything but a case of the eight — and a fatal
            // rather than a throw for that reason: what it catches is a
            // lowering that put something else in the slot.
            return Err(Fault::fatal(format!(
                "Core\\Test::request expected a Core\\Http\\Method case, got {ordinal}"
            )));
        };
        let Some(target) = args[1].as_text() else {
            // Unreachable from source, exactly as the arm above is: the row's
            // second parameter is `CoreTy::Text`, so `E0401` refuses anything
            // that is not a string before any of this runs.
            return Err(Fault::fatal(
                "Core\\Test::request expected a string for its path".to_owned(),
            ));
        };
        let mount = args[4].as_text().unwrap_or("");
        let spec = described(ctx, &verb, target, args)?;
        // [`links_through`] picks the mount row by it, after
        // `nvs_config::mount::folded_host` reads it as the server's door does.
        let host = spec
            .host()
            .map(|host| crate::http::text_copy_of(host, REQUEST_MEMBER))
            .transpose()?;
        let inbound = spec.build_within(REQUEST_MEMBER)?;
        let answered = match nvs_runtime::inproc::answer(
            ctx,
            Box::new(inbound),
            |mounts, handlers| links_through(mounts, mount, host.as_deref(), handlers),
        ) {
            Ok(answered) => answered,
            Err(refusal) => return Err(Fault::thrown(format!(
                "Core\\Test::request could not run the request: {refusal}"
            ))),
        };
        let (mut completion, after_response) = match answered {
            // The server's door refused the request before the program ran: a
            // forged write or a body over `[limits] upload_total`. Its answer has
            // no body and no header, as the server's has.
            nvs_runtime::inproc::Answered::Door(status) => {
                return Ok(crate::instance::build(
                    &RESPONSE,
                    [
                        Value::int(i64::from(status)),
                        Value::bytes(nvs_runtime::NvsStr::new(b"")),
                        Value::array(nvs_runtime::NvsArray::new()),
                        Value::null(),
                        Value::null(),
                    ],
                ));
            }
            // An old path: the door's `308`, whose one header is `Location`.
            nvs_runtime::inproc::Answered::Moved(location) => {
                let mut values = nvs_runtime::NvsArray::new();
                values.append(Value::text(&location));
                let mut headers = nvs_runtime::NvsArray::new();
                headers.set(nvs_runtime::NvsStr::new(b"location"), Value::array(values));
                return Ok(crate::instance::build(
                    &RESPONSE,
                    [
                        Value::int(308),
                        Value::bytes(nvs_runtime::NvsStr::new(b"")),
                        Value::array(headers),
                        Value::null(),
                        Value::null(),
                    ],
                ));
            }
            nvs_runtime::inproc::Answered::Ran {
                completion,
                after_response,
            } => (completion, after_response),
        };

        // The call returned after the request's after-response work, and a task
        // of it that failed fails the test (`rule:testing/in-process-request`).
        if let Some(message) = after_response {
            return Err(failed(
                ctx,
                "request",
                &format!("an after-response task of the request failed: {message}"),
                Value::null(),
            ));
        }
        // A request that failed answers what the server answers for one: `500`
        // and no body, whatever it declared or wrote before it failed
        // (`nvs-server`'s `answer`). A test of an error path then sees the
        // response production sends, and `error()` names what ended it.
        if !completion.ok {
            let error = completion.error.as_ref().map_or_else(Value::null, |failure| {
                Value::text(&format!("{}: {}", failure.class, failure.message))
            });
            return Ok(crate::instance::build(
                &RESPONSE,
                [
                    Value::int(500),
                    Value::bytes(nvs_runtime::NvsStr::new(b"")),
                    Value::array(nvs_runtime::NvsArray::new()),
                    Value::null(),
                    error,
                ],
            ));
        }
        // `Core\Response`'s default status, applied here rather than left `null`: a program
        // that only echoed answered `200`, and making a test say so would be
        // making every test say so.
        let status = i64::from(completion.status.unwrap_or(200));
        // `Core\Response::sendFile` leaves a name and writes no byte, and the
        // server opens the file at the connection under the static policy's
        // media type (`nvs-server`'s `finished`). There is no connection here,
        // so the file is read now and typed by the same table, and a test sees
        // the body and the `Content-Type` a visitor is sent. The member already
        // asked the program's `fs.read` for the name, as it does for the server,
        // so the completion reads it (`Completion::read_file_body`).
        let file = match completion.read_file_body() {
            Some((path, bytes)) => {
                // A file larger than the test may still hold stops the read before it is
                // whole, and the test ends on its memory limit as any allocation would.
                let bytes = bytes.map_err(|error| {
                    if error.kind() == std::io::ErrorKind::OutOfMemory {
                        // no case can reach this: a read stopped on the ceiling has recorded the
                        // breach, as `nvs-runtime`'s `a_file_body_is_read_within_the_memory_ceiling`
                        // asserts, so the fatal below is only the fallback for a breach not recorded.
                        return ctx.memory_breach().unwrap_or_else(|| {
                            Fault::fatal(
                                "Core\\Test::request: the file the response sent does not fit in \
                                 the memory limit",
                            )
                        });
                    }
                    // no case can reach this: a case never runs `Core\Test::request` against
                    // a unit, so a file gone between `sendFile` and this read is asserted by
                    // `a_response_that_sends_a_file_answers_with_its_bytes_and_its_media_type`.
                    Fault::thrown(format!(
                        "Core\\Test::request could not read the file the response sent, `{}`: \
                         {error}",
                        path.display()
                    ))
                })?;
                completion.content_type = Some(nvs_runtime::host::file_media_type(&path).into());
                Some(bytes)
            }
            None => None,
        };
        let headers = answered_headers(&completion);
        // The body is kept as `bytes`, so a route that answered with bytes
        // that are not UTF-8 still returns a response. `body`, `json` and
        // `jsonAs` throw for them (`body_text`). The answer to a `HEAD` has its
        // headers and no body: the server's HTTP layer sends none
        // (RFC 9110 § 9.3.2), so a test reads none either.
        let body = if verb == "HEAD" {
            Value::bytes(nvs_runtime::NvsStr::new(b""))
        } else {
            let octets = match file {
                Some(octets) => octets,
                None => {
                    // An output of several chunks is joined first, and its
                    // chunks are there until then.
                    nvs_runtime::affordable(Some(completion.output.len()), REQUEST_MEMBER)?;
                    std::mem::take(&mut completion.output).into_bytes()
                }
            };
            Value::bytes(nvs_runtime::NvsStr::new(&octets))
        };
        Ok(crate::instance::build(
            &RESPONSE,
            [
                Value::int(status),
                body,
                headers,
                Value::null(),
                Value::null(),
            ],
        ))
    }
}

/// The header lines a finished request answers with, grouped as
/// [`HEADERS_SLOT`] holds them.
///
/// **The server's own composition, in its order**: `Content-Type` first — the
/// declared media type, or [`nvs_runtime::host::ECHOED_MEDIA_TYPE`] for a
/// program that only echoed — and then every row the program declared, a
/// replacing row taking the place of every line under its name and an
/// appending row joining them (`nvs-server`'s `answer` and `overrides`). So a
/// `Location` from a redirect, a `Set-Cookie` from a session and a header set
/// with `setHeader` are all here, and a test sees what a visitor is sent.
///
/// The headers the server adds for itself — a length, a date, the deployment's
/// policy headers — are not: they are facts about a connection and a
/// configuration, and a test's subject is the program.
fn answered_headers(completion: &nvs_runtime::host::Completion) -> Value {
    let mut groups: Vec<(String, Vec<&str>)> = vec![(
        "content-type".to_owned(),
        vec![
            completion
                .content_type
                .as_deref()
                .unwrap_or(nvs_runtime::host::ECHOED_MEDIA_TYPE),
        ],
    )];
    for row in &completion.headers {
        let name = row.name.to_ascii_lowercase();
        match groups.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, lines)) if row.append => lines.push(&row.value),
            Some((_, lines)) => *lines = vec![&row.value],
            None => groups.push((name, vec![&row.value])),
        }
    }
    let mut out = nvs_runtime::NvsArray::new();
    for (name, lines) in groups {
        let mut values = nvs_runtime::NvsArray::new();
        for line in lines {
            values.append(Value::text(line));
        }
        out.set(
            nvs_runtime::NvsStr::new(name.as_bytes()),
            Value::array(values),
        );
    }
    Value::array(out)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::status(): uint` — the code the program declared.
    fn nvs_core_test_response_status(_ctx, args: [1]) {
        response_slot(args, STATUS_SLOT, "status")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::body(): string` — the bytes the program wrote, as
    /// text.
    ///
    /// The first call checks the bytes and keeps the `string` in [`TEXT_SLOT`].
    /// That `string` is the body slot's own allocation retagged, as
    /// `Core\Http\Response::text` does, so no call allocates, and a later call
    /// returns the kept `string` without checking the bytes again. Memory: one
    /// string reference per response, freed with it.
    ///
    /// # Errors
    ///
    /// [`body_text`]'s `RuntimeError` for bytes that are not UTF-8, on every
    /// call, since a failed check keeps nothing.
    fn nvs_core_test_response_body(_ctx, args: [1]) {
        let object = crate::instance::receiver(args[0], &RESPONSE, "body")?;
        let kept = crate::instance::slot(object, TEXT_SLOT);
        if kept.as_text().is_none() {
            let body = crate::instance::slot(object, BODY_SLOT);
            body_text(&body, "body")?;
            let payload = body.buffer_ptr().ok_or_else(|| {
                Fault::fatal(format!(
                    "{RESPONSE_NAME}::body found a non-`bytes` body slot"
                ))
            })?;
            #[expect(
                unsafe_code,
                reason = "the receiver owns a reference for the length of the call, so the \
                          body slot it holds is live, which is `OwnedValue::retained`'s \
                          whole obligation, and the payload the fresh reference belongs to \
                          was just checked to be well-formed UTF-8, which is `NvsStr`'s own \
                          invariant for a `Tag::Str`"
            )]
            #[expect(
                clippy::disallowed_methods,
                reason = "`body_text` checked these bytes above"
            )]
            let text = unsafe {
                // The retained reference passes to the handle made from `payload`.
                let _ = nvs_runtime::OwnedValue::retained(body).into_raw();
                Value::str(nvs_runtime::NvsStr::from_raw(payload))
            };
            crate::instance::set_slot(object, TEXT_SLOT, text);
        }
        crate::instance::read_slot(args, &RESPONSE, TEXT_SLOT, "body")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::bytes(): bytes` — the bytes the program wrote,
    /// whatever they are.
    ///
    /// The slot is shared with the caller, not copied: a `bytes` value is
    /// never written in place while a second reference to it exists.
    fn nvs_core_test_response_bytes(_ctx, args: [1]) {
        crate::instance::read_slot(args, &RESPONSE, BODY_SLOT, "bytes")
    }
}

/// The field [`nvs_core_test_response_header`] does not join, and the field
/// [`nvs_core_test_response_cookies`] reads — lower-cased, as the slot's keys are.
const SET_COOKIE_FIELD: &str = "set-cookie";

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::header(string $name): ?string` — one field of the
    /// answer, its lines joined by `, ` as `Core\Request::header` joins a
    /// request's (RFC 9110 § 5.3), and `null` where the answer carried none.
    ///
    /// `Set-Cookie` is refused whether or not the answer carried one, on
    /// `Core\Http\Response::header`'s reasoning: two cookies joined parse as
    /// neither, and a rule that depended on what the program happened to set
    /// is a rule no test could be written against. The message names the two
    /// readers that do read it, since this class's `headers` takes no name.
    ///
    /// # Errors
    ///
    /// A `LogicError` for `Set-Cookie`. A [`Fault::fatal`] for a receiver that
    /// is not a `Core\Test\Response` or a `$name` that is not text, both
    /// unreachable from source.
    fn nvs_core_test_response_header(_ctx, args: [2]) -> Value, owns nvs_runtime::NvsStr, at 1 {
        let object = crate::instance::receiver(args[0], &RESPONSE, "header")?;
        let name = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{RESPONSE_NAME}::header expected a `string` name, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        if name.eq_ignore_ascii_case(SET_COOKIE_FIELD) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{RESPONSE_NAME}::header(): two `Set-Cookie` lines joined into one string \
                     are not a cookie; `cookies()` reads the cookies and \
                     `headers()[\"set-cookie\"]` reads the lines one by one"
                ),
            ));
        }
        crate::http::joined_field(object, HEADERS_SLOT, name, RESPONSE_NAME)
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::headers(): array<array<string>>` — every field of
    /// the answer, keyed by the lower-cased name with one entry per line, which
    /// is `Core\Request::headers`' shape. The slot is that answer already, so
    /// this hands it back with a reference of the caller's own.
    fn nvs_core_test_response_headers(_ctx, args: [1]) {
        response_slot(args, HEADERS_SLOT, "headers")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::cookies(): array<string>` — the cookies the
    /// answer's `Set-Cookie` lines set, by name.
    ///
    /// Each line is read as RFC 6265 § 5.2 has a user agent read it: the pair
    /// is the text before the first `;`, the name is what precedes its first
    /// `=`, both are trimmed of spaces and tabs, and a line with no `=` or an
    /// empty name sets nothing. A later line for a name replaces the earlier
    /// value, which is what a browser keeps. The value is not decoded, for
    /// `Core\Request::cookie`'s reason: it is then the same text
    /// `Core\Response::addCookie` wrote and a request would carry back.
    ///
    /// # Errors
    ///
    /// A [`Fault::fatal`] for a receiver that is not a `Core\Test\Response`,
    /// unreachable from source.
    fn nvs_core_test_response_cookies(_ctx, args: [1]) {
        let object = crate::instance::receiver(args[0], &RESPONSE, "cookies")?;
        let mut out = nvs_runtime::NvsArray::new();
        if let Some(lines) =
            crate::http::field_lines(object, HEADERS_SLOT, SET_COOKIE_FIELD, RESPONSE_NAME)?
        {
            for line in crate::http::each_line(&lines) {
                let text = line.as_str_bytes().unwrap_or_default();
                if let Some((name, value)) = cookie_pair(text) {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "cut from a header line's `string` at ASCII bytes"
                    )]
                    out.set(nvs_runtime::NvsStr::new(name), Value::str(nvs_runtime::NvsStr::new(value)));
                }
            }
        }
        Ok(Value::array(out))
    }
}

/// The name and value one `Set-Cookie` line sets, or `None` where it sets
/// nothing — [`nvs_core_test_response_cookies`]' reading of RFC 6265 § 5.2.
pub(crate) fn cookie_pair(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let pair = line.split(|byte| *byte == b';').next().unwrap_or_default();
    fn trim(bytes: &[u8]) -> &[u8] {
        let padding = |byte: &u8| *byte == b' ' || *byte == b'\t';
        let start = bytes
            .iter()
            .position(|byte| !padding(byte))
            .unwrap_or(bytes.len());
        let end = bytes
            .iter()
            .rposition(|byte| !padding(byte))
            .map_or(start, |at| at + 1);
        &bytes[start..end.max(start)]
    }
    let equals = pair.iter().position(|byte| *byte == b'=')?;
    let name = trim(&pair[..equals]);
    (!name.is_empty()).then(|| (name, trim(&pair[equals + 1..])))
}

/// `body`, a [`BODY_SLOT`] value, as text, or the one `RuntimeError` every
/// reader of `member` throws for bytes that are not UTF-8.
///
/// `body`, `json` and `jsonAs` share it, so a test that reads a PDF route's
/// body through any of them sees the same message, naming the member it
/// called.
fn body_text<'a>(body: &'a Value, member: &str) -> Result<&'a str, Fault> {
    // Unreachable from source: `nvs_core_test_request` fills the slot with a
    // `bytes` and nothing else writes it.
    let octets = body.as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "{RESPONSE_NAME}::{member} found a non-`bytes` body slot"
        ))
    })?;
    std::str::from_utf8(octets).map_err(|err| {
        Fault::thrown(format!(
            "{RESPONSE_NAME}::{member}(): the response body is not valid UTF-8 at byte {}, so it \
             is not a string. Use `bytes()` to read it.",
            err.valid_up_to()
        ))
    })
}

/// What [`response_text`] says about an empty body for `json` and `jsonAs`.
///
/// `Core\Request`'s reason: `mixed` cannot tell "the program wrote nothing"
/// from a body holding the document `null`, and the two must not read alike.
const NO_JSON: &str = "and no bytes are not the document `null`";

/// `body`, a [`BODY_SLOT`] value, as the text of the one document `member`
/// reads, or the `ParseError` `Core\Request`'s `json` and `jsonAs` throw for an
/// empty body. `empty` ends that error's sentence.
///
/// The empty body is refused by name and not left to the parser. The JSON
/// readers' reason is [`NO_JSON`]'s. The HTML parser repairs an empty text into
/// an empty page, so a test would search a page the program never wrote. Bytes
/// that are not UTF-8 are [`body_text`]'s `RuntimeError` first.
fn response_text<'a>(body: &'a Value, member: &str, empty: &str) -> Result<&'a str, Fault> {
    let text = body_text(body, member)?;
    if text.is_empty() {
        let message = format!("{RESPONSE_NAME}::{member}(): the program wrote no body, {empty}");
        return Err(crate::issue::parse_error("", message));
    }
    Ok(text)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::json({ maximumDepth?: uint }): mixed` — the body decoded
    /// as `Core\Json::decode` decodes it, with `Core\Request::json`'s bag,
    /// default and errors.
    ///
    /// **It holds nothing**, where `Core\Request::json` holds its first reading:
    /// that hold exists because a request body is claimed once, and nothing
    /// about a captured body is single-use. A test asks once or twice, so every
    /// call decodes again rather than adding a slot.
    ///
    /// # Errors
    ///
    /// `LogicError` for a `maximumDepth` outside `1..=1024`, and [`response_text`]'s
    /// `ParseError`s plus one for a body that does not parse at that depth.
    fn nvs_core_test_response_json(_ctx, args: [2]) {
        let object = crate::instance::receiver(args[0], &RESPONSE, "json")?;
        let max = crate::json::max_depth(&args[1], "Core\\Test\\Response::json")?;
        let body = crate::instance::slot(object, BODY_SLOT);
        let text = response_text(&body, "json", NO_JSON)?;
        crate::json::read(text, max).map_err(|why| {
            crate::issue::parse_error("", format!("{RESPONSE_NAME}::json(): {why}"))
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::html(): Core\Xml\Node` — the body as the tree
    /// `Core\Html::parse` returns for it.
    ///
    /// It holds nothing, for `json`'s reason: every call parses again.
    ///
    /// # Errors
    ///
    /// [`response_text`]'s, and the memory limit's and the deadline's `FATAL`.
    fn nvs_core_test_response_html(ctx, args: [1]) {
        let object = crate::instance::receiver(args[0], &RESPONSE, "html")?;
        let body = crate::instance::slot(object, BODY_SLOT);
        let text = response_text(&body, "html", "so there is no page to read")?;
        let member = r"Core\Test\Response::html";
        let tree = crate::html::bounded_polled(ctx, text, member)?;
        crate::xml::instance_polled(ctx, member, tree, &[])
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::jsonAs<T>({ maximumDepth?: uint }): T` — the body hydrated
    /// into `T`, which is `Core\Json::decodeAs` over the body, with
    /// `Core\Request::jsonAs`' bag, default and errors.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values: `crate::registry::WRITTEN_CLASS_MEMBERS` puts this member on
    /// the roster whose helper is handed a `nvs_runtime::ClassDesc`, the
    /// `array<...>` flag and an inline shape's wire contract ahead of
    /// everything, receiver included. So the receiver is argument 3.
    ///
    /// Not a `tainted` source (`nvs_types::derive::reads_a_peers_octets`): the
    /// body is what the program under test wrote, so a field of `T` need not
    /// declare `tainted` to receive it.
    ///
    /// # Errors
    ///
    /// `LogicError` for a `T` carrying no codec and for a `maximumDepth` outside
    /// the bag's range, `ParseError` for a body that is not the document `T`
    /// decodes from.
    fn nvs_core_test_response_json_as(ctx, args: [5]) {
        // Unreachable from source: `nvs_ir::lower` writes all three out of the
        // type argument at the call site, and a call naming none is `E0442`.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Test\\Response::jsonAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Test\\Response::jsonAs` was called with no list flag in \
             argument 1",
        ))?;
        let shape = args[2].as_shape_codec();
        let object = crate::instance::receiver(args[3], &RESPONSE, "jsonAs")?;
        let max = crate::json::max_depth(&args[4], "Core\\Test\\Response::jsonAs")?;
        #[expect(
            unsafe_code,
            reason = "the descriptor came out of a `ClassDescConst` the compiled \
                      unit owns, so it outlives this call"
        )]
        unsafe {
            crate::json::check_codec(class, shape, "Core\\Test\\Response::jsonAs")?;
        }
        let body = crate::instance::slot(object, BODY_SLOT);
        let text = response_text(&body, "jsonAs", NO_JSON)?;
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of the constants a \
                      compiled unit owns, so both outlive this call and every \
                      object made from it"
        )]
        unsafe {
            crate::json::decode_checked(ctx, class, shape, text, max, list, "Core\\Test\\Response::jsonAs")
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\Response::error(): ?string` — the class and message of the
    /// error that ended a failed request, or `null` ([`ERROR_SLOT`]).
    fn nvs_core_test_response_error(_ctx, args: [1]) {
        response_slot(args, ERROR_SLOT, "error")
    }
}

/// One [`RESPONSE`] slot, handed to the caller with a reference of its own.
///
/// `Core\Script\ExitReport`'s `slot_of` one class over, and the accounting is
/// the same: the slot's reference belongs to the receiver, and a value crossing
/// out of a member needs one that does not.
fn response_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &RESPONSE, member)?;
    let held = crate::instance::slot(receiver, index);
    #[expect(
        unsafe_code,
        reason = "the slot's reference belongs to the receiver, which is live for \
                  the length of the call, and this value is being handed to the \
                  caller — which is exactly `OwnedValue::retained`'s obligation"
    )]
    // SAFETY: the receiver owns the slot's reference and outlives this call.
    let held = unsafe { nvs_runtime::OwnedValue::retained(held) };
    Ok(held.into_raw())
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertSame(T $actual, T $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s identity row, which is [`identity::value_identical`] and nothing
    /// added to it.
    fn nvs_core_test_assert_same(ctx, args: [3]) {
        if identity::value_identical(args[0], args[1]) {
            return Ok(held(ctx, "assertSame"));
        }
        Err(failed_comparison(
            ctx,
            "assertSame",
            &format!(
                "`$actual` is {}, `$expected` is {}",
                shown(args[0]),
                shown(args[1])
            ),
            args[2],
            (args[0], args[1]),
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertEquals(T $actual, T $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s value row: [`identity::value_identical`] everywhere except two
    /// objects, which are compared through `rule:classes/comparable`'s `Comparable::compareTo`.
    fn nvs_core_test_assert_equals(ctx, args: [3]) {
        if equals(ctx, args[0], args[1], &BY_VALUE)? {
            return Ok(held(ctx, "assertEquals"));
        }
        Err(failed_comparison(
            ctx,
            "assertEquals",
            &format!(
                "`$actual` is {}, `$expected` is {}",
                shown(args[0]),
                shown(args[1])
            ),
            args[2],
            (args[0], args[1]),
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertEqualsDeep(T $actual, T $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s structural walk, which reports **where** the two differ rather
    /// than only that they do.
    fn nvs_core_test_assert_equals_deep(ctx, args: [3]) {
        let mut walk = DeepWalk {
            ctx,
            proven: Proven::new(),
        };
        let Some(diff) = walk.difference(args[0], args[1], 0, &Path::Subject)? else {
            return Ok(held(ctx, "assertEqualsDeep"));
        };
        let at = if diff.path.is_empty() {
            "the value itself".to_owned()
        } else {
            format!("`$actual{}`", diff.path)
        };
        Err(failed_comparison(
            ctx,
            "assertEqualsDeep",
            &format!(
                "the two differ at {at}: `$actual` is {}, `$expected` is {}",
                diff.actual, diff.expected
            ),
            args[2],
            (args[0], args[1]),
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNotSame(T $actual, T $expected, { message?: string }): void`:
    /// holds exactly where `assertSame` fails. The message quotes one value,
    /// because the two are the same, and the record carries no comparison for
    /// an editor to show as a difference.
    fn nvs_core_test_assert_not_same(ctx, args: [3]) {
        if !identity::value_identical(args[0], args[1]) {
            return Ok(held(ctx, "assertNotSame"));
        }
        Err(failed(
            ctx,
            "assertNotSame",
            &format!("`$actual` and `$expected` are both {}", shown(args[0])),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNotEquals(T $actual, T $expected, { message?: string }): void`:
    /// holds exactly where `assertEquals` fails. An object pair with no
    /// `compareTo` throws here too, so a class that cannot be compared never
    /// passes as different.
    fn nvs_core_test_assert_not_equals(ctx, args: [3]) {
        if !equals(ctx, args[0], args[1], &BY_VALUE_NEGATED)? {
            return Ok(held(ctx, "assertNotEquals"));
        }
        Err(failed(
            ctx,
            "assertNotEquals",
            &format!("`$actual` and `$expected` are both {}", shown(args[0])),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertGreaterThan(T $actual, T $limit, { message?: string }): void`:
    /// holds where `$actual > $limit` is `true` ([`judge_order`]).
    fn nvs_core_test_assert_greater_than(ctx, args: [3]) {
        judge_order(ctx, "Core\\Test::assertGreaterThan", args, std::cmp::Ordering::is_gt)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertGreaterThanOrEqual(T $actual, T $limit, { message?: string }): void`:
    /// holds where `$actual >= $limit` is `true` ([`judge_order`]).
    fn nvs_core_test_assert_greater_than_or_equal(ctx, args: [3]) {
        judge_order(ctx, "Core\\Test::assertGreaterThanOrEqual", args, std::cmp::Ordering::is_ge)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertLessThan(T $actual, T $limit, { message?: string }): void`:
    /// holds where `$actual < $limit` is `true` ([`judge_order`]).
    fn nvs_core_test_assert_less_than(ctx, args: [3]) {
        judge_order(ctx, "Core\\Test::assertLessThan", args, std::cmp::Ordering::is_lt)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertLessThanOrEqual(T $actual, T $limit, { message?: string }): void`:
    /// holds where `$actual <= $limit` is `true` ([`judge_order`]).
    fn nvs_core_test_assert_less_than_or_equal(ctx, args: [3]) {
        judge_order(ctx, "Core\\Test::assertLessThanOrEqual", args, std::cmp::Ordering::is_le)
    }
}

/// The four ordering members' one body: orders `$actual` against `$limit` as
/// the operators do, and holds where `passes` accepts the order. A `NaN` has
/// no order, so every member fails on one. The record carries no comparison,
/// because `$limit` is a bound and not the value a test expected. `name` is
/// the member's full name, a constant, so a check that passes allocates
/// nothing to name itself.
///
/// # Errors
///
/// The failed assertion, or what [`operator_order`] throws.
fn judge_order(
    ctx: &mut Ctx,
    name: &'static str,
    args: &[Value],
    passes: fn(std::cmp::Ordering) -> bool,
) -> Result<Value, Fault> {
    let member = name.trim_start_matches("Core\\Test::");
    if operator_order(ctx, args[0], args[1], name)?.is_some_and(passes) {
        return Ok(held(ctx, member));
    }
    Err(failed(
        ctx,
        member,
        &format!(
            "`$actual` is {}, `$limit` is {}",
            shown(args[0]),
            shown(args[1])
        ),
        args[2],
    ))
}

/// The order `<` and its siblings give a pair: `compareTo` for two objects,
/// and [`nvs_runtime::value_ordering`] for every other pair. `None` where a
/// side is `NaN`.
///
/// # Errors
///
/// A `LogicError` for two objects of different classes, as beside the
/// operator (`rule:classes/comparable-is-same-class-only`): a
/// `compareTo(self $other)` reads its argument as its own class, so it must
/// not run. A catchable throw for a pair with no order, and what `compareTo`
/// itself throws.
fn operator_order(
    ctx: &mut Ctx,
    actual: Value,
    limit: Value,
    name: &str,
) -> Result<Option<std::cmp::Ordering>, Fault> {
    if actual.tag() != Some(Tag::Object) || limit.tag() != Some(Tag::Object) {
        return nvs_runtime::value_ordering(actual, limit);
    }
    crate::ordering::one_class(actual, limit, name)?;
    match nvs_runtime::call_compare_to(ctx, actual, limit, name)? {
        Some(verdict) => crate::ordering::sign_of(verdict, name).map(Some),
        None => Err(Fault::thrown(format!(
            "`{name}` cannot order {}. Its class must implement `Comparable`.",
            shown(actual)
        ))),
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertFalse(bool $actual, { message?: string }): void`: the
    /// negation of `assertTrue`, over the same declared `bool`.
    fn nvs_core_test_assert_false(ctx, args: [2]) {
        // Unreachable from source: the parameter is a declared `bool` in `CLASS`.
        let actual = args[0].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertFalse expected {:?}, got tag {}",
                Tag::Bool,
                args[0].tag_byte()
            ))
        })?;
        if !actual {
            return Ok(held(ctx, "assertFalse"));
        }
        Err(failed(ctx, "assertFalse", "`$actual` is true", args[1]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNotNull(mixed $actual, { message?: string }): void`:
    /// the negation of `assertNull`. The checker does not narrow the argument
    /// (`rule:types/narrowing`).
    fn nvs_core_test_assert_not_null(ctx, args: [2]) {
        if matches!(args[0].tag(), None | Some(Tag::Null)) {
            return Err(failed(ctx, "assertNotNull", "`$actual` is null", args[1]));
        }
        Ok(held(ctx, "assertNotNull"))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertContainsText(string $actual, string $needle, { message?: string }): void`:
    /// holds where `Core\Str::contains` returns `true`. An empty needle fails,
    /// because every string contains it and the test would check nothing.
    fn nvs_core_test_assert_contains_text(ctx, args: [3]) {
        const MEMBER: &str = "assertContainsText";
        let actual = text_side(&args[0], MEMBER)?;
        let needle = text_side(&args[1], MEMBER)?;
        if needle.is_empty() {
            return Err(failed(ctx, MEMBER, EMPTY_NEEDLE, args[2]));
        }
        let found =
            crate::str::first_match(ctx, actual, needle, "Core\\Test::assertContainsText")?;
        if found.is_some() {
            return Ok(held(ctx, MEMBER));
        }
        Err(failed(
            ctx,
            MEMBER,
            &format!(
                "`$actual` does not contain `$needle`: `$actual` is {}, `$needle` is {}",
                shown(args[0]),
                shown(args[1])
            ),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNotContainsText(string $actual, string $needle, { message?: string }): void`:
    /// holds where `Core\Str::contains` returns `false`. The message gives the
    /// first match's position as `Core\Str::indexOf` counts it. An empty needle
    /// fails with the same text as in `assertContainsText`.
    fn nvs_core_test_assert_not_contains_text(ctx, args: [3]) {
        const MEMBER: &str = "assertNotContainsText";
        let actual = text_side(&args[0], MEMBER)?;
        let needle = text_side(&args[1], MEMBER)?;
        if needle.is_empty() {
            return Err(failed(ctx, MEMBER, EMPTY_NEEDLE, args[2]));
        }
        let found =
            crate::str::first_match(ctx, actual, needle, "Core\\Test::assertNotContainsText")?;
        let Some(byte) = found else {
            return Ok(held(ctx, MEMBER));
        };
        let at = crate::granularity::DEFAULT.index_of_byte_of(&args[0], actual, byte);
        Err(failed(
            ctx,
            MEMBER,
            &format!(
                "`$actual` contains `$needle` at character {at}: `$actual` is {}, `$needle` is {}",
                shown(args[0]),
                shown(args[1])
            ),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertHasText(?string $actual, { message?: string }): void`:
    /// holds where the string has a character that is not white space
    /// ([`has_text`]). The message says which kind of no text it found.
    fn nvs_core_test_assert_has_text(ctx, args: [2]) {
        const MEMBER: &str = "assertHasText";
        if matches!(args[0].tag(), None | Some(Tag::Null)) {
            return Err(failed(ctx, MEMBER, "`$actual` is null", args[1]));
        }
        let actual = text_side(&args[0], MEMBER)?;
        if has_text(ctx, actual, "Core\\Test::assertHasText")? {
            return Ok(held(ctx, MEMBER));
        }
        if actual.is_empty() {
            return Err(failed(ctx, MEMBER, "`$actual` is empty", args[1]));
        }
        Err(failed(
            ctx,
            MEMBER,
            &format!("`$actual` is only whitespace: {}", shown(args[0])),
            args[1],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNoText(?string $actual, { message?: string }): void`:
    /// the negation of `assertHasText`, so `null` holds.
    fn nvs_core_test_assert_no_text(ctx, args: [2]) {
        const MEMBER: &str = "assertNoText";
        if matches!(args[0].tag(), None | Some(Tag::Null)) {
            return Ok(held(ctx, MEMBER));
        }
        let actual = text_side(&args[0], MEMBER)?;
        if !has_text(ctx, actual, "Core\\Test::assertNoText")? {
            return Ok(held(ctx, MEMBER));
        }
        Err(failed(
            ctx,
            MEMBER,
            &format!("`$actual` has text: {}", shown(args[0])),
            args[1],
        ))
    }
}

/// What both substring members report for an empty `$needle`.
const EMPTY_NEEDLE: &str = "`$needle` is empty";

/// One `string` argument of a text member.
///
/// # Errors
///
/// A [`Fault::fatal`] for any other tag. It is unreachable from source: the
/// parameter is [`CoreTy::Text`] in [`CLASS`].
fn text_side<'a>(value: &'a Value, member: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Test::{member} expected {:?}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// How many characters [`has_text`] reads between two polls of the deadline.
const TEXT_POLL_CHARS: usize = 64 * 1024;

/// Whether `text` has a character outside Unicode's `White_Space` property. It
/// stops at the first one, so only a long run of white space is read far.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`
/// (`rule:http-server/time-is-bounded-inside-a-helper`).
fn has_text(ctx: &Ctx, text: &str, member: &str) -> Result<bool, Fault> {
    for (read, c) in text.chars().enumerate() {
        if !c.is_whitespace() {
            return Ok(true);
        }
        if read % TEXT_POLL_CHARS == TEXT_POLL_CHARS - 1 {
            nvs_runtime::poll_deadline(ctx, member)?;
        }
    }
    Ok(false)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertTrue(bool $actual, { message?: string }): void` — `rule:testing/assertions-are-typed`'s
    /// predicate row, and the one member whose subject is a *declared* `bool`
    /// rather than a [`CoreTy::Var`].
    ///
    /// A `mixed` subject resolved through `rule:expressions/truthy-positions`'s truthy table would have
    /// been the PHPUnit reading, and it is the wrong one here: that rule makes a
    /// **condition** the one place a value is tested without `as`, and an
    /// argument is not one. So `assertTrue($rows)` is refused where it is
    /// written, exactly as `if` would accept it and `bool $b = $rows;` would
    /// not, and a test meaning to assert a non-empty array says
    /// `Core\Arr::isEmpty($rows)` or writes the comparison out.
    fn nvs_core_test_assert_true(ctx, args: [2]) {
        // Unreachable from source, and the doc comment above says why the
        // parameter is spelled that way: it is a declared `bool` in `CLASS`,
        // so `assertTrue($rows)` over anything else is `E0401: expected bool,
        // found mixed` at the checker rather than a truthy conversion here.
        let actual = args[0].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertTrue expected {:?}, got tag {}",
                Tag::Bool,
                args[0].tag_byte()
            ))
        })?;
        if actual {
            return Ok(held(ctx, "assertTrue"));
        }
        Err(failed(ctx, "assertTrue", "`$actual` is false", args[1]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNull(mixed $actual, { message?: string }): void` — `rule:testing/assertions-are-typed`'s
    /// second predicate row.
    ///
    /// The subject is `mixed` rather than a `?T`: `rule:types/conversion` makes `mixed`
    /// the one position that admits every type, and a `?T` parameter would
    /// refuse the `string` half of the very question this member asks about a
    /// union. What it costs is that a subject whose declared type cannot hold
    /// `null` at all still compiles — a mistake `rule:types/single-value-types`'s single-value types
    /// would have to be extended to `null` to catch, which is not this
    /// member's to decide.
    fn nvs_core_test_assert_null(ctx, args: [2]) {
        if matches!(args[0].tag(), None | Some(Tag::Null)) {
            return Ok(held(ctx, "assertNull"));
        }
        Err(failed(
            ctx,
            "assertNull",
            &format!("`$actual` is {}", shown(args[0])),
            args[1],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertCount(array<T> $actual, uint $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s third predicate row, and the one whose subject row had to be
    /// decided rather than read off that rule.
    ///
    /// The subject is an `array<T>` and nothing else, and the count is a
    /// `uint`, which is `Core\Arr::count`'s own signature: a length is a
    /// question `Core` answers per domain — `Core\Str::length` counts
    /// characters and `Core\Bytes::length` counts bytes — so a union subject
    /// here would be a *fourth* answer to "how long is it", decided by a tag
    /// rather than by the member the author named. A `string` subject is
    /// therefore written `Core\Test::assertSame(Core\Str::length($s), 3)`,
    /// which says which length it meant.
    fn nvs_core_test_assert_count(ctx, args: [3]) {
        // Unreachable from source: `array<T>` in `CLASS`, so a `mixed`
        // subject is `E0401: expected array<mixed>, found mixed` and a
        // `?array<string>` is the same code over the union.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertCount expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so it is live for the length of this call"
        )]
        let count = unsafe { nvs_runtime::nvs_array_count(array) }.cast_unsigned();
        // Unreachable from source for the same reason as the subject above:
        // parameter 1 is `CoreTy::Uint`, so a `mixed` count is `E0401:
        // expected uint, found mixed` at the second argument.
        let expected = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertCount expected {:?}, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        if count == expected {
            return Ok(held(ctx, "assertCount"));
        }
        Err(failed(
            ctx,
            "assertCount",
            &format!("`$actual` holds {count} entries, `$expected` is {expected}"),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertContains(array<T> $actual, T $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s membership row, whose subject and comparison are
    /// [`crate::arr`]'s `Core\Arr::contains` rather than a second reading of
    /// either.
    ///
    /// The subject is an `array<T>` and the needle is that same `T`, which is
    /// the signature `Core\Arr::contains` already carries, so
    /// `Core\Test::assertContains($xs, $x)` holds exactly when
    /// `Core\Arr::contains($xs, $x)` is `true` and the library asks membership
    /// once. What "is the needle" means is therefore
    /// [`identity::value_identical`] — `rule:expressions/equality-semantics`'s numeric row included, so
    /// `[1.0]` contains `1` — and not `rule:classes/comparable`'s `compareTo`: `assertEquals` is
    /// the member that names an object comparison, and a membership test whose
    /// comparison changed with the element type is the silent fallback
    /// `rule:testing/assertions-are-typed` refuses.
    ///
    /// A `string` subject is refused for `assertCount`'s reason: a substring is
    /// a different containment, and `Core\Test::assertContainsText` names it.
    fn nvs_core_test_assert_contains(ctx, args: [3]) {
        // Unreachable from source: `array<T>` in `CLASS`, so a `mixed` subject
        // is `E0401: expected array<mixed>, found mixed` and a `?array<string>`
        // is the same code over the union — `assertCount`'s subject exactly.
        let array = crate::arr::borrowed(args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertContains expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?);
        let mut from = 0usize;
        let mut count = 0usize;
        while let Some(slot) = array.next_slot(from) {
            from = slot + 1;
            count += 1;
            let value = array.value_at(slot).unwrap_or_else(Value::null);
            if identity::value_identical(value, args[1]) {
                return Ok(held(ctx, "assertContains"));
            }
        }
        Err(failed(
            ctx,
            "assertContains",
            &format!(
                "`$actual` holds {count} entries and none is `$expected`, which is {}",
                shown(args[1])
            ),
            args[2],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertMatchesInline(mixed $actual, string $expected, {message?: string}):
    /// void` — `rule:testing/inline-snapshots`'s inline snapshot.
    ///
    /// The comparison is between two *renderings*, and only one of them is
    /// built here: `$actual` goes through [`crate::debug::rendered`], which is
    /// `Core\Debug::render`'s own text, and `$expected` is the literal the
    /// author wrote. Reusing that renderer rather than growing one is what
    /// makes a snapshot something a developer can produce by dumping the value
    /// — and it is also what carries `rule:errors/record-transformations`'s redaction into a snapshot,
    /// so a `secret` property renders as its placeholder and a snapshot cannot
    /// become the place a secret is committed (`rule:testing/inline-snapshots`'s own last sentence).
    ///
    /// The subject is `mixed` and not `T`: the whole point is that a value of
    /// any shape has *one* canonical text, and a type variable here would only
    /// name the type of a thing that is about to become a string.
    ///
    /// **The `--update` half of `rule:testing/inline-snapshots` is split across three crates, and this is
    /// its runtime end.** Splicing the produced value back into the source
    /// needs the *span* of the `$expected` literal, and nothing at runtime
    /// holds one — a helper is called with a value, not with the expression
    /// that built it. So all this member contributes is the pair of texts
    /// ([`nvs_runtime::SnapshotMismatch`]); the span comes from
    /// `nvs_types::ExprTypeTable::inline_snapshots`, a compile-time row per
    /// *written* call carrying the literal's file, span and enclosing method,
    /// and `nvs-cli`'s runner joins the two by the expected text within the
    /// test that produced it. Searching the source for the literal instead was
    /// considered and refused: the workflow `rule:testing/inline-snapshots` describes starts from an empty
    /// `""`, which occurs everywhere.
    ///
    /// The record is written on every mismatch, whatever the run was started
    /// with, for the reason the ledger entry beside it is: a flag may decide
    /// what is *written to disk* and may not decide what a run observed.
    fn nvs_core_test_assert_matches_inline(ctx, args: [3]) {
        // Unreachable from source: parameter 1 is `CoreTy::Text` in `CLASS`, so
        // a non-string expectation is `E0401` at the checker. Parameter 0 is
        // `mixed` and needs no check at all.
        let expected = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertMatchesInline expected {:?}, got tag {}",
                Tag::Str,
                args[1].tag_byte()
            ))
        })?;
        let produced = crate::debug::rendered(args[0]);
        if produced == expected {
            return Ok(held(ctx, "assertMatchesInline"));
        }
        let detail = asked_text(
            format_args!("the rendering is {produced:?}, and the snapshot holds {expected:?}"),
            "assertMatchesInline",
        )?;
        nvs_runtime::affordable(Some(expected.len()), "Core\\Test::assertMatchesInline")?;
        ctx.record_snapshot_mismatch(expected.to_owned(), produced);
        Err(failed(ctx, "assertMatchesInline", &detail, args[2]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertThrows(callable $body, string $expected, { message?: string }): void`
    /// — `rule:testing/assertions-are-typed`'s last row, and the one member whose subject is a
    /// **`callable`** and whose expectation is a class.
    ///
    /// The expectation is a `string` because `ParseError::class` is one
    /// (`rule:types/class-reference`): a fully qualified name, compiled in as a
    /// constant, so the match is by name and no class value has to exist for a
    /// member to take one. The checker takes only a `C::class` written at the
    /// call whose `C` is a class of the `Throwable` tree
    /// (`nvs_types::testing::reject_unwritten_thrown_class`), so the name is
    /// always one the class table carries. What decides it is
    /// [`nvs_runtime::Ctx::pending_conforms_to`], whose own docs own the
    /// decision that an **ancestor** matches and the wiring that reading rests
    /// on: a context holding no exception class table has no ancestry to read,
    /// which that method asserts on rather than letting it arrive here as a
    /// non-match (`nvs_runtime::ctx::wiring`).
    ///
    /// The three edges are [`nvs_core_test_assert_does_not_throw`]'s, judged
    /// the other way round: a body that returned is the failure, a body that
    /// threw the wrong class is the other failure — reported with the class it
    /// *did* throw and that throw's message, which is the whole of what tells
    /// a reader whether the test or the code is wrong — and a `FATAL` or an
    /// `EXITED` is nobody's assertion to judge and propagates unchanged.
    ///
    /// The matched throw is consumed here for
    /// [`nvs_core_test_assert_does_not_throw`]'s reason, and so is the
    /// unmatched one: this member's verdict is what propagates on both edges,
    /// so a `catch` around it sees one class rather than two depending on
    /// which failure it was.
    ///
    /// Consuming the throw is not discharging a **ledger** entry, and a body
    /// whose throw was a failed assertion keeps its own: it really did fail,
    /// and `Core\Test::expectFailure` is the one member that discharges one.
    /// So `assertThrows(…, Core\Test\Failure::class)` holds *and* leaves the
    /// provoked failure recorded, which is why a test asserting that an
    /// assertion fails writes `expectFailure` instead.
    fn nvs_core_test_assert_throws(ctx, args: [3]) {
        // Unreachable from source: the checker takes only a written
        // `C::class` here, and `::class` is a `string`.
        let expected = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Test::assertThrows expected {:?}, got tag {}",
                Tag::Str,
                args[1].tag_byte()
            ))
        })?.to_owned();
        match nvs_runtime::call_callable(ctx, args[0], &[]) {
            Ok(result) => {
                #[expect(
                    unsafe_code,
                    reason = "`call_callable` hands back a value the caller owns, and \
                              this one is never handed on"
                )]
                let result = unsafe { nvs_runtime::OwnedValue::from_raw(result) };
                drop(result);
                Err(failed(
                    ctx,
                    "assertThrows",
                    &format!("`$body` returned without throwing {expected}"),
                    args[2],
                ))
            }
            Err(Fault::Pending(nvs_runtime::THROWN)) => {
                if ctx.pending_conforms_to(&expected) {
                    ctx.discard_pending();
                    return Ok(held(ctx, "assertThrows"));
                }
                let thrown = ctx
                    .pending_class()
                    .unwrap_or_else(|| "an exception with no class".to_owned());
                let detail = with_thrown_message(
                    ctx,
                    format!("`$body` threw {thrown}, not {expected}"),
                    "assertThrows",
                )?;
                Err(failed(ctx, "assertThrows", &detail, args[2]))
            }
            Err(other) => Err(other),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertDoesNotThrow(callable $body, { message?: string }): void`
    /// — `rule:testing/runner-is-strict`'s member, and the first of the two whose subject is a
    /// **`callable`** rather than a value.
    ///
    /// It is `rule:testing/runner-is-strict`'s own way out of the empty-ledger rule: a test whose whole
    /// claim is that some call completes has an assertion to write, so
    /// `nvs_cli::runner` can name this member rather than only the rule.
    ///
    /// Three edges, and only the middle one is this member's:
    ///
    /// * The body **returned**. Its value is released — a `callable`'s answer
    ///   is the caller's, and this member is not the one that wants it — and
    ///   the assertion held.
    /// * The body **threw**, which is [`nvs_runtime::THROWN`] and nothing else.
    ///   The pending throw is taken here, because the assertion's own verdict
    ///   is what propagates: leaving it set would replace this member's
    ///   `Core\Test\Failure` with the exception it is reporting, and a `catch`
    ///   around the assertion would then see the wrong class. Its message is
    ///   quoted into the detail, which is the whole of what the reader needs.
    /// * The body ended the **request** — a [`nvs_runtime::FATAL`] or an
    ///   [`nvs_runtime::EXITED`], and an internal [`Fault`] with them. None of
    ///   those is a throw a `catch` could see either (`rule:errors/escalation-ladder`), so none is
    ///   this member's to judge: it propagates unchanged.
    ///
    /// A **failed assertion** inside the body throws like anything else, so it
    /// fails this one too — and its own ledger entry stays, since it really
    /// did fail. `Core\Test::expectFailure` is the member that discharges one;
    /// this member never does.
    fn nvs_core_test_assert_does_not_throw(ctx, args: [2]) {
        match nvs_runtime::call_callable(ctx, args[0], &[]) {
            Ok(result) => {
                #[expect(
                    unsafe_code,
                    reason = "`call_callable` hands back a value the caller owns, and \
                              this one is never handed on"
                )]
                let result = unsafe { nvs_runtime::OwnedValue::from_raw(result) };
                drop(result);
                Ok(held(ctx, "assertDoesNotThrow"))
            }
            Err(Fault::Pending(nvs_runtime::THROWN)) => {
                let detail =
                    with_thrown_message(ctx, "`$body` threw".to_owned(), "assertDoesNotThrow")?;
                Err(failed(ctx, "assertDoesNotThrow", &detail, args[1]))
            }
            Err(other) => Err(other),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::expectFailure(callable $body): void` — `rule:testing/failure-ledger`'s one
    /// greppable spelling for "this failure was on purpose".
    ///
    /// It runs `$body`, requires that an assertion inside it **failed**, and
    /// removes that entry from the ledger — which is the only way an entry ever
    /// leaves it. Everything about the shape follows from the ledger being the
    /// record and the throw being control flow:
    ///
    /// * The question asked is *what the ledger says*, not what class was
    ///   thrown. A body that caught its own failure and returned normally still
    ///   failed, and `rule:testing/failure-ledger`'s silently-passing test is precisely the program that
    ///   would otherwise sneak through here.
    /// * A body in which nothing failed is itself a failure, recorded and
    ///   raised through [`failed`] like any other — so wrapping *this* call in
    ///   a `catch` cannot erase it either.
    /// * Only the failures are discharged. A passing assertion inside `$body`
    ///   really ran, and `rule:testing/runner-is-strict` counts it.
    ///
    /// The pending throw is consumed only where a failure was discharged *and*
    /// the throw is a `Core\Test\Failure`, because only then is it the failure
    /// this member consumed. A body that caught its failed assertion and then
    /// raised something else propagates that second throw: it is the subject
    /// breaking, which the test has not said it expected. The class is read by
    /// name through [`Ctx::pending_class`], which answers with or without an
    /// exception class table installed.
    fn nvs_core_test_expect_failure(ctx, args: [1]) {
        let mark = ctx.assertion_count();
        let outcome = nvs_runtime::call_callable(ctx, args[0], &[]);
        let discharged = ctx.discharge_failures_from(mark);
        if let Ok(result) = outcome {
            #[expect(
                unsafe_code,
                reason = "`call_callable` hands back a value the caller owns, and \
                          this one is never handed on"
            )]
            let result = unsafe { nvs_runtime::OwnedValue::from_raw(result) };
            drop(result);
        } else if discharged == 0
            || ctx.pending_class().as_deref() != Some(ThrownClass::TestFailure.name())
        {
            return outcome;
        } else {
            ctx.discard_pending();
        }
        if discharged == 0 {
            return Err(failed(
                ctx,
                "expectFailure",
                "the callable ran without a failed assertion",
                Value::null(),
            ));
        }
        Ok(held(ctx, "expectFailure"))
    }
}

/// The [`Fault`] every failed assertion raises, with the `{ message?: string }`
/// option in front of it where one was given.
///
/// A **catchable** throw rather than a [`Fault::fatal`]: `rule:testing/failure-ledger` makes the
/// ledger the record and the throw the control flow, and a test that means to
/// assert its subject throws has to be able to run one inside a `try` — which
/// is what `Core\Test::assertThrows` is written over.
///
/// The class is `Core\Test\Failure` — [`ThrownClass::TestFailure`], one row of
/// `nvs_hir::errors::TREE` like any other — rather than the bare
/// [`Fault::thrown`]'s `RuntimeError`, because `rule:testing/failure-ledger`'s own worked example catches
/// it **by name**: a composite assertion that meant to intercept a failed
/// assertion would otherwise have to catch every "the world said no" beside it.
/// This is the one throw site the whole surface funnels through, so naming the
/// class here is what names it for all three members.
///
/// It is also the one place a **failed** entry reaches `rule:testing/failure-ledger`'s ledger, and the
/// order matters: the entry is recorded before the [`Fault`] is handed back, so
/// there is no edge on which the throw exists and the record does not. That is
/// the whole of what makes the ledger something a `catch` cannot erase.
///
/// A message the request cannot afford is the `FATAL` of [`failure_text`], and
/// leaves no entry.
fn failed(ctx: &mut Ctx, member: &'static str, detail: &str, message: Value) -> Fault {
    let text = match failure_text(member, detail, message) {
        Ok(text) => text,
        Err(past_the_limit) => return past_the_limit,
    };
    ctx.record_assertion(member, Some(text.clone()));
    Fault::thrown_as(ThrownClass::TestFailure, text)
}

/// [`failed`] for an assertion that compares two values: the entry also
/// carries both of them, walked into record nodes, so the runner's record of
/// the failure has `actual` and `expected` beside its message
/// (`rule:errors/record-producers`).
///
/// Outside a test it is [`failed`]: nothing reads the two values there, so
/// neither is walked, and the context keeps a count and no entry
/// (`nvs_runtime::Ctx::record_assertion`).
fn failed_comparison(
    ctx: &mut Ctx,
    member: &'static str,
    detail: &str,
    message: Value,
    (actual, expected): (Value, Value),
) -> Fault {
    if !ctx.owned_by_test() {
        return failed(ctx, member, detail, message);
    }
    let text = match failure_text(member, detail, message) {
        Ok(text) => text,
        Err(past_the_limit) => return past_the_limit,
    };
    let compared = nvs_runtime::Compared {
        actual: nvs_runtime::record::node(actual),
        expected: nvs_runtime::record::node(expected),
    };
    ctx.record_failed_comparison(member, text.clone(), compared);
    Fault::thrown_as(ThrownClass::TestFailure, text)
}

/// A failed assertion's message, with the `{ message?: string }` option in
/// front of it where one was given.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the memory limit. The ask is
/// for the text as it grows and for the copy the ledger keeps.
fn failure_text(member: &str, detail: &str, message: Value) -> Result<String, Fault> {
    let given = message.as_text().filter(|given| !given.is_empty());
    let length = given
        .map_or(0, |given| given.len())
        .saturating_add(detail.len());
    nvs_runtime::affordable(
        Some(length.saturating_mul(4)),
        &format!("Core\\Test::{member}"),
    )?;
    Ok(match given {
        Some(given) => format!("{given}: Core\\Test::{member} failed: {detail}"),
        None => format!("Core\\Test::{member} failed: {detail}"),
    })
}

/// `text` as a `String` of its exact length, which the memory limit is asked
/// for first. It writes `text` twice, the first time only to count its bytes.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the memory limit.
fn asked_text(text: std::fmt::Arguments<'_>, member: &str) -> Result<String, Fault> {
    use std::fmt::Write as _;

    /// Counts the bytes that are written to it.
    struct Count(usize);

    impl std::fmt::Write for Count {
        fn write_str(&mut self, piece: &str) -> std::fmt::Result {
            self.0 = self.0.saturating_add(piece.len());
            Ok(())
        }
    }

    // Neither writer fails, so neither result says anything.
    let mut count = Count(0);
    let _ = count.write_fmt(text);
    let mut out = String::with_capacity(nvs_runtime::affordable(
        Some(count.0),
        &format!("Core\\Test::{member}"),
    )?);
    let _ = out.write_fmt(text);
    Ok(out)
}

/// `before` and the message of the pending throw, which this takes. The memory
/// limit is asked for the message and for the copy in the result.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the memory limit.
fn with_thrown_message(ctx: &mut Ctx, before: String, member: &str) -> Result<String, Fault> {
    if let Some(length) = ctx.pending_message_len() {
        nvs_runtime::affordable(
            Some(length.saturating_mul(2).saturating_add(before.len())),
            &format!("Core\\Test::{member}"),
        )?;
    }
    Ok(match ctx.take_pending() {
        Some(message) => format!("{before}: {message}"),
        None => before,
    })
}

/// Adds `piece` to `out`, a message that grows with what a test recorded, and
/// asks the memory limit before `out` grows.
///
/// # Errors
///
/// [`crate::regex::grow`]'s, a `FATAL` past the memory limit.
fn add(out: &mut String, piece: &str, name: &str) -> Result<(), Fault> {
    crate::regex::grow(out, piece.len(), name)?;
    out.push_str(piece);
    Ok(())
}

/// [`failed`]'s other half: the entry an assertion that **held** leaves, and
/// the `void` it answers.
///
/// A passing assertion records too, because `rule:testing/runner-is-strict`'s "a test that asserts nothing
/// fails" is a question about how many entries a test produced — a ledger of
/// failures alone cannot answer it. It allocates nothing: `member` is the
/// literal the member names itself with.
fn held(ctx: &mut Ctx, member: &'static str) -> Value {
    ctx.record_assertion(member, None);
    Value::null()
}

// ============================================================================
// The object rows — what `assertEquals` and `assertEqualsDeep` substitute
// ============================================================================

/// How [`equals`] names the member it compares for, and what that member's
/// author can write for a class with no `compareTo`.
struct ValueMember {
    /// The member's full name.
    name: &'static str,
    /// The members to write in its place.
    instead: &'static str,
}

/// `assertEquals`, and `assertCalled`'s arguments, which compare as it does.
const BY_VALUE: ValueMember = ValueMember {
    name: "Core\\Test::assertEquals",
    instead: "`Core\\Test::assertEqualsDeep` for a structural comparison, or \
              `Core\\Test::assertSame` for identity",
};

/// `assertNotEquals`.
const BY_VALUE_NEGATED: ValueMember = ValueMember {
    name: "Core\\Test::assertNotEquals",
    instead: "`Core\\Test::assertNotSame` for identity",
};

/// `rule:testing/assertions-are-typed`'s value comparison: `rule:expressions/equality-semantics`'s table, with the object row answered
/// by `rule:classes/comparable`'s
/// `compareTo` instead of by pointer identity.
///
/// # Errors
///
/// A `LogicError` for two objects of different classes, before `compareTo`
/// runs ([`crate::ordering::one_class`]).
/// A catchable [`Fault::thrown`] naming [`ValueMember::instead`] where both operands
/// are objects of one class that declares no `compareTo` — the module doc's
/// object row states why that refusal is made here rather than at the call
/// site. Or the callee's own failure, propagated as [`Fault::Pending`] by
/// `nvs_runtime::call_method`.
fn equals(
    ctx: &mut Ctx,
    actual: Value,
    expected: Value,
    member: &ValueMember,
) -> Result<bool, Fault> {
    if actual.tag() != Some(Tag::Object) || expected.tag() != Some(Tag::Object) {
        return Ok(identity::value_identical(actual, expected));
    }
    let ValueMember { name, instead } = member;
    crate::ordering::one_class(actual, expected, name)?;
    let Some(answer) = nvs_runtime::call_method(ctx, actual, "compareTo", &[expected], name)?
    else {
        return Err(Fault::thrown(format!(
            "{name} compares an object only through `Comparable`, and {} declares no \
             `compareTo` — write {instead}",
            shown(actual)
        )));
    };
    answer
        .as_int()
        .map(|ordering| ordering == 0)
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{name} expected an `int` from `compareTo`, got a `{}`",
                answer.tag().map_or("value", nvs_runtime::Tag::describe)
            ))
        })
}

/// One walk of `Core\Test::assertEqualsDeep` over two values.
///
/// It copies no entry and no key of an array. It asks the memory limit before
/// [`Proven`] grows and before it writes a path or a key, and it reads the
/// deadline once per pair of values.
struct DeepWalk<'c> {
    /// The request, for its deadline.
    ctx: &'c Ctx,
    /// The pairs this walk has found equal.
    proven: Proven,
}

/// The member [`DeepWalk`] stops for.
const DEEP: &str = "Core\\Test::assertEqualsDeep";

/// Where a [`DeepWalk`] is: one step per level, each borrowed from the level
/// above, so a pair that is equal writes no path. [`MAX_DEPTH`] bounds the
/// chain.
enum Path<'a> {
    /// The value the assertion was given.
    Subject,
    /// An array's entry, below the array.
    Key(&'a Path<'a>, &'a SlotKey),
    /// An object's property, below the object.
    Property(&'a Path<'a>, &'a str),
}

impl Path<'_> {
    /// At least the bytes [`Self::write`] adds, where every key is UTF-8.
    fn length(&self) -> usize {
        match self {
            Self::Subject => 0,
            Self::Key(above, key) => above.length().saturating_add(key_length(key) + 4),
            Self::Property(above, name) => above.length().saturating_add(name.len() + 2),
        }
    }

    /// Adds the path to `out`, as a program would subscript it.
    fn write(&self, out: &mut String) {
        match self {
            Self::Subject => {}
            Self::Key(above, key) => {
                above.write(out);
                out.push_str("[\"");
                match key {
                    SlotKey::Index(index) => out.push_str(&index.to_string()),
                    SlotKey::Str(key) => out.push_str(&String::from_utf8_lossy(key.as_bytes())),
                }
                out.push_str("\"]");
            }
            Self::Property(above, name) => {
                above.write(out);
                out.push_str("->");
                out.push_str(name);
            }
        }
    }

    /// The path as text, for a report.
    ///
    /// # Errors
    ///
    /// [`report_room`]'s.
    fn written(&self) -> Result<String, Fault> {
        let length = self.length();
        report_room(length)?;
        let mut out = String::with_capacity(length);
        self.write(&mut out);
        Ok(out)
    }
}

/// Asks the memory limit for a report with `length` bytes of keys: the text
/// itself, and the copies the member makes of it before [`failure_text`] asks
/// for its own.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, a `FATAL` past the limit.
fn report_room(length: usize) -> Result<(), Fault> {
    nvs_runtime::affordable(Some(length.saturating_mul(8)), DEEP).map(|_| ())
}

/// The most bytes `key` has as text.
fn key_length(key: &SlotKey) -> usize {
    match key {
        // The decimal of an `i64`, with its sign.
        SlotKey::Index(_) => 20,
        SlotKey::Str(key) => key.as_bytes().len(),
    }
}

/// Whether two arrays have the same key at one place. A list's position and a
/// map's decimal text are one key.
fn same_key(actual: &SlotKey, expected: &SlotKey) -> bool {
    match (actual, expected) {
        (SlotKey::Index(actual), SlotKey::Index(expected)) => actual == expected,
        (SlotKey::Str(actual), SlotKey::Str(expected)) => actual.as_bytes() == expected.as_bytes(),
        _ => actual.to_str().as_bytes() == expected.to_str().as_bytes(),
    }
}

/// How deep [`DeepWalk::difference`] descends before it refuses to answer.
const MAX_DEPTH: usize = 64;

/// The pairs of objects, and of arrays where one has a second owner, that one
/// [`DeepWalk`] has already found equal, by address.
///
/// Two graphs that each reach one node along many paths — a node whose two
/// properties hold the same child, repeated down [`MAX_DEPTH`] levels — would
/// otherwise be walked once per path, which is exponential in the depth and
/// hangs the assertion. An array may be an entry of many others in the same way.
/// With this set each such pair is walked once. It costs one entry per pair
/// found equal, for the length of one
/// assertion call. An address is a sound key here because both arguments own
/// their graphs for the whole walk and the walk runs no program code, so no
/// object or array is freed and no address is reused while the set is alive. Only a
/// finished comparison is recorded, so a cycle still reaches the depth cap.
type Proven = std::collections::HashSet<(usize, usize)>;

/// One difference: where it is, and what each side holds there.
struct Diff {
    /// The path from the subject, written as a program would subscript it —
    /// empty for the subject itself.
    path: String,
    /// What `$actual` holds there, rendered by [`shown`].
    actual: String,
    /// What `$expected` holds there.
    expected: String,
}

impl DeepWalk<'_> {
    /// Where `actual` and `expected` first differ under `rule:testing/assertions-are-typed`'s structural walk, or
    /// `None` when they agree everywhere.
    ///
    /// The scalar, `string` and `bytes` rows are [`identity::value_identical`]'s,
    /// so nothing about `rule:expressions/equality-semantics` is read a second time here; what this adds is
    /// the two container rows and the object one, each of which the deep member
    /// exists to descend rather than to answer by identity.
    ///
    /// # Errors
    ///
    /// A catchable [`Fault::thrown`] past [`MAX_DEPTH`] levels of containment.
    /// An Novis array cannot contain itself (`rule:expressions/equality-semantics`), so the only structure
    /// that can recur is an object graph, and a depth cap is what bounds it —
    /// refusing to answer is the honest outcome, an assertion that quietly compared
    /// half a graph being worse than one that says it could not.
    ///
    /// A `FATAL` past the deadline or the memory limit.
    fn difference(
        &mut self,
        actual: Value,
        expected: Value,
        depth: usize,
        path: &Path<'_>,
    ) -> Result<Option<Diff>, Fault> {
        nvs_runtime::poll_deadline(self.ctx, DEEP)?;
        if depth >= MAX_DEPTH {
            return Err(Fault::thrown(format!(
                "Core\\Test::assertEqualsDeep walked {MAX_DEPTH} levels of containment at \
                 `$actual{}` without reaching a scalar — compare a narrower subject, or \
                 `Core\\Test::assertSame` if identity is what was meant",
                path.written()?
            )));
        }
        match (actual.tag(), expected.tag()) {
            (Some(Tag::Array), Some(Tag::Array)) => {
                self.array_difference(actual, expected, depth, path)
            }
            (Some(Tag::Object), Some(Tag::Object)) => {
                self.object_difference(actual, expected, depth, path)
            }
            _ => leaf(actual, expected, path),
        }
    }

    /// `rule:expressions/equality-semantics`'s array row, descended rather than answered: the same length,
    /// the same keys in the same order, and every value equal by this walk.
    fn array_difference(
        &mut self,
        actual: Value,
        expected: Value,
        depth: usize,
        path: &Path<'_>,
    ) -> Result<Option<Diff>, Fault> {
        let (Some(mine), Some(theirs)) = (actual.array_ptr(), expected.array_ptr()) else {
            return leaf(actual, expected, path);
        };
        let pair = (mine.addr(), theirs.addr());
        let (left, right) = (crate::arr::borrowed(mine), crate::arr::borrowed(theirs));
        // An array with one owner is reached again only through a pair that is met
        // again itself, so it needs no entry of its own.
        let shared = left.refcount() > 1 || right.refcount() > 1;
        if shared && self.proven.contains(&pair) {
            return Ok(None);
        }
        if left.count() != right.count() {
            return Ok(Some(Diff {
                path: path.written()?,
                actual: shown(actual),
                expected: shown(expected),
            }));
        }
        let (mut from, mut from_theirs) = (0_usize, 0_usize);
        while let (Some(slot), Some(slot_theirs)) =
            (left.next_slot(from), right.next_slot(from_theirs))
        {
            (from, from_theirs) = (slot + 1, slot_theirs + 1);
            let (Some(key), Some(key_theirs)) = (left.slot_key(slot), right.slot_key(slot_theirs))
            else {
                continue;
            };
            if !same_key(&key, &key_theirs) {
                report_room(key_length(&key).saturating_add(key_length(&key_theirs)))?;
                let named = |key: &SlotKey| {
                    let text = key.to_str();
                    format!("a key `{}`", String::from_utf8_lossy(text.as_bytes()))
                };
                return Ok(Some(Diff {
                    actual: named(&key),
                    expected: named(&key_theirs),
                    path: path.written()?,
                }));
            }
            let mine = left.value_at(slot).unwrap_or_else(Value::null);
            let theirs = right.value_at(slot_theirs).unwrap_or_else(Value::null);
            let at = Path::Key(path, &key);
            if let Some(diff) = self.difference(mine, theirs, depth + 1, &at)? {
                return Ok(Some(diff));
            }
        }
        if shared {
            self.prove(pair)?;
        }
        Ok(None)
    }

    /// Records that `pair` is equal.
    ///
    /// # Errors
    ///
    /// [`nvs_runtime::affordable`]'s, a `FATAL` where the memory limit has no
    /// room for the larger table.
    fn prove(&mut self, pair: (usize, usize)) -> Result<(), Fault> {
        let growth = nvs_runtime::budget::table_growth(
            self.proven.len(),
            self.proven.capacity(),
            size_of::<(usize, usize)>(),
        );
        if growth > 0 {
            nvs_runtime::affordable(Some(growth), DEEP)?;
        }
        self.proven.insert(pair);
        Ok(())
    }

    /// `rule:testing/assertions-are-typed`'s walk of an object: the same class, then every declared property
    /// compared by this walk.
    ///
    /// The class is compared first and by **name**, because two objects of two
    /// classes that happen to share a field set are not the same value and saying
    /// so at the first differing property would name the wrong thing.
    fn object_difference(
        &mut self,
        actual: Value,
        expected: Value,
        depth: usize,
        path: &Path<'_>,
    ) -> Result<Option<Diff>, Fault> {
        let (Some(left), Some(right)) = (actual.obj_ptr(), expected.obj_ptr()) else {
            return leaf(actual, expected, path);
        };
        let pair = (left as usize, right as usize);
        // The one shortcut, and the reason a shared sub-object in both graphs does
        // not spend the depth budget twice: one allocation is equal to itself under
        // every row of this walk.
        if std::ptr::eq(left, right) || self.proven.contains(&pair) {
            return Ok(None);
        }
        let left = handle(left);
        let right = handle(right);
        if left.class_name() != right.class_name() {
            return Ok(Some(Diff {
                path: path.written()?,
                actual: shown(actual),
                expected: shown(expected),
            }));
        }
        #[expect(
            unsafe_code,
            reason = "the descriptor is of the unit's class table, of a `Core` table or of \
                      `DOUBLES`. Each outlives every instance of its classes, and the \
                      caller's value keeps this instance for the walk"
        )]
        let desc = unsafe { &*left.class() };
        for slot in (0..left.field_count().min(right.field_count()))
            .filter(|slot| !desc.is_hidden_slot(*slot))
        {
            let number;
            let name = if let Some(name) = desc.field_name(slot) {
                name
            } else {
                number = slot.to_string();
                &number
            };
            let at = Path::Property(path, name);
            let Some(diff) =
                self.difference(left.field(slot), right.field(slot), depth + 1, &at)?
            else {
                continue;
            };
            // `rule:errors/record-transformations`'s redaction row, at the one place this module renders a
            // value a program declared `secret`: the comparison still descends —
            // whether two secrets agree is not itself a secret — but neither side is
            // quoted back into a message a build log keeps.
            return Ok(Some(if desc.field_is_secret(slot) {
                Diff {
                    path: at.written()?,
                    actual: REDACTED.to_owned(),
                    expected: REDACTED.to_owned(),
                }
            } else {
                diff
            }));
        }
        self.prove(pair)?;
        Ok(None)
    }
}

/// [`DeepWalk::difference`]'s non-container rows, answered by identity.
fn leaf(actual: Value, expected: Value, path: &Path<'_>) -> Result<Option<Diff>, Fault> {
    if identity::value_identical(actual, expected) {
        return Ok(None);
    }
    Ok(Some(Diff {
        path: path.written()?,
        actual: shown(actual),
        expected: shown(expected),
    }))
}

/// What a `secret`-typed property, and a recorded argument of a `secret`
/// parameter, renders as wherever this module would otherwise quote its value.
const REDACTED: &str = "«redacted»";

/// A borrowed handle on a live object allocation, for reading its class and its
/// slots without taking a reference this walk would then have to release.
fn handle(ptr: *mut nvs_runtime::ObjHeader) -> std::mem::ManuallyDrop<nvs_runtime::NvsObj> {
    #[expect(
        unsafe_code,
        reason = "the caller's value owns a reference to a live allocation, so it \
                  is live for this borrow; the handle is never dropped, so the \
                  reference is not released twice"
    )]
    std::mem::ManuallyDrop::new(unsafe { nvs_runtime::NvsObj::from_raw(ptr) })
}

// ============================================================================
// Rendering a side of a failure
// ============================================================================

/// `value` as a failure message quotes it — short, and never the whole of a
/// container.
///
/// A message is written to a build log, so a subject the test happened to build
/// out of a large input would otherwise choose how many bytes that log gains —
/// the same bound [`crate::uuid`] puts on a rejected operand, for the same
/// reason. A container names its size rather than its contents, because
/// `assertEqualsDeep` has already said *where* the two differ and the leaf it
/// names is what a reader wants quoted.
fn shown(value: Value) -> String {
    match value.tag() {
        None | Some(Tag::Null) => "null".to_owned(),
        Some(Tag::Unset) => "never written".to_owned(),
        Some(Tag::Bool) => (value.as_bool() == Some(true)).to_string(),
        Some(Tag::Int | Tag::EnumInt) => value.as_int().unwrap_or(0).to_string(),
        Some(Tag::Uint | Tag::EnumUint) => value.as_uint().unwrap_or(0).to_string(),
        Some(Tag::Float) => value.as_float().unwrap_or(f64::NAN).to_string(),
        Some(Tag::Decimal) => value
            .as_decimal()
            .map_or_else(|| "0".to_owned(), |decimal| decimal.to_string()),
        Some(Tag::Str) => format!("\"{}\"", quoted(value.as_str_bytes().unwrap_or_default())),
        Some(Tag::Bytes) => format!("{} bytes", value.as_bytes().unwrap_or_default().len()),
        Some(Tag::Array) => value.array_ptr().map_or_else(
            || "an array".to_owned(),
            |array| format!("an array of {}", crate::arr::borrowed(array).count()),
        ),
        Some(Tag::Object) => value.obj_ptr().map_or_else(
            || "an object".to_owned(),
            |ptr| format!("a `{}`", handle(ptr).class_name()),
        ),
        Some(Tag::Class) => format!("class `{}`", value.named_class().unwrap_or_default()),
    }
}

/// A `string`'s first [`SHOWN_CHARS`] characters, with an ellipsis where
/// anything was dropped. Decoded lossily for [`crate::debug`]'s reason: a
/// `string` is UTF-8 by `rule:types/bytes`'s promise, so a run that is not is exactly
/// what a failing assertion is there to show.
fn quoted(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out: String = text.chars().take(SHOWN_CHARS).collect();
    if text.chars().nth(SHOWN_CHARS).is_some() {
        out.push('…');
    }
    out
}

/// How much of a quoted `string` [`quoted`] keeps.
const SHOWN_CHARS: usize = 64;

// ============================================================================
// A double's representation — the trampoline table and the descriptor cache
// ============================================================================

/// How many methods an interface a test doubles may declare: the length of
/// [`TRAMPOLINES`], and a bound on nothing else.
///
/// A generated table has to have a length, and this one is set well above the
/// interfaces a test doubles — this module's *a trampoline carries its slot in
/// its own identity* owns what it costs. [`descriptor_for`] is where an
/// interface past it is refused by name.
pub(crate) const METHOD_CEILING: usize = 32;

/// Slot 0 of a double: the calls it has answered, keyed by method name.
pub(crate) const RECORD_SLOT: usize = 0;

/// Slot 1: the real implementation a `partial` delegates to, or `null` for a
/// double that delegates to nothing.
pub(crate) const REAL_SLOT: usize = 1;

/// Slot `FIRST_METHOD_SLOT + i`: the callable answering method *i* of the
/// receiver's own method table, in the name order
/// [`nvs_runtime::ClassTable::set_methods`] sorts that table into.
pub(crate) const FIRST_METHOD_SLOT: usize = 2;

/// What every one of a double's field names starts with, and what a
/// trampoline drops to recover its method name.
///
/// No property name can carry it, so an erased `$double->now`
/// (`rule:types/erased-member-access`) finds nothing and the representation
/// stays unspellable.
const SIGIL: char = '$';

/// [`RECORD_SLOT`]'s field name.
const RECORD_FIELD: &str = "$calls";

/// [`REAL_SLOT`]'s field name.
const REAL_FIELD: &str = "$real";

/// One method a double answers, as [`descriptor_for`] needs it.
///
/// [`Self::arity`] is the **method's** parameter count, because a call passes
/// that many arguments and [`answer`] releases them all. The checker gives it
/// ([`crate::registry::ANSWERED_COUNT_MEMBERS`]). [`Self::params`] has the tags
/// the callable declares, read off its slots, and
/// [`nvs_runtime::CALLABLE_PARAM_TAG_ANY`] for each parameter the callable does
/// not take. For a method a `partial` delegates both are `$real`'s row's, that
/// row being the one that will answer the call.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    /// The method's name, without [`SIGIL`].
    pub(crate) name: String,
    /// How many parameters the method declares, the receiver excluded —
    /// [`nvs_runtime::MethodRow::arity`].
    pub(crate) arity: u32,
    /// Which [`Tag`] each of those requires —
    /// [`nvs_runtime::MethodRow::param_tags`].
    pub(crate) params: u64,
    /// What `$real`'s row says of the method, where the shape left it to
    /// `$real`. `None` where a callable of the shape answers it.
    pub(crate) delegated: Option<Delegated>,
}

/// The rest of `$real`'s row behind a delegated [`Answer`]: every fact a call
/// by name compares before it runs the method.
///
/// [`delegated`] calls the real method with no check of its own. The checker
/// compared a written call with the interface. A call through `mixed` or
/// `Core\Reflect` is compared with the double's row alone, so that row says
/// all that `$real`'s does. A callable of the shape needs none of this:
/// [`nvs_runtime::call_callable`] compares the arguments itself.
#[derive(Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact of a `MethodRow`"
)]
pub(crate) struct Delegated {
    param_names: std::sync::Arc<[String]>,
    param_types: std::sync::Arc<[String]>,
    param_classes: std::sync::Arc<[Option<Vec<String>>]>,
    param_checks: std::sync::Arc<[Option<nvs_runtime::SlotCheck>]>,
    public: bool,
    protected: bool,
    is_static: bool,
    by_reference: bool,
    /// Whether the declared result carries `secret`
    /// ([`nvs_runtime::ClassDesc::method_returns_secret`]).
    returns_secret: bool,
}

/// The class a double of `interface` belongs to, defined on first use — one
/// per `(interface, real class, rows)`, which is this module's
/// *one descriptor per …* decision and what makes the table O(call sites).
///
/// `real` is the class a `partial` delegates to and `None` for a plain double.
/// `answers` is one entry per method the double publishes a row for; a method
/// the shape leaves unimplemented is not among them.
///
/// # Errors
///
/// A catchable [`ThrownClass::Logic`] naming both counts where the interface
/// declares more methods than [`METHOD_CEILING`].
pub(crate) fn descriptor_for(
    member: &str,
    interface: *const nvs_runtime::ClassDesc,
    real: Option<*const nvs_runtime::ClassDesc>,
    answers: &[Answer],
) -> Result<*const nvs_runtime::ClassDesc, Fault> {
    let mut doubles = doubles();
    let real = real.map(|desc| doubles.behind(desc));
    #[expect(
        unsafe_code,
        reason = "the interface is argument 0, a descriptor of the unit that runs \
                  this call. `real` is the class of the object in `$real`, which \
                  the call keeps: a class of that unit, a `Core` class or a class \
                  of `DOUBLES`, and the last two live as long as the process. For \
                  a partial's class `Doubles::behind` gives the class of the \
                  first object behind it that is no partial, which the chain of \
                  `$real` slots keeps"
    )]
    let (name, behind) = unsafe {
        (
            (*interface).name(),
            real.map(|desc| (*desc).name().to_owned()),
        )
    };
    if answers.len() > METHOD_CEILING {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): `{name}` declares {} method(s), and one double stands in \
                 for at most {METHOD_CEILING}",
                answers.len()
            ),
        ));
    }

    // The field order **is** the row order: `set_methods` sorts its rows by
    // name, and slot `FIRST_METHOD_SLOT + i` has to hold method `i` of that
    // sorted table for a trampoline to find its own callable by its own slot.
    let mut ordered: Vec<&Answer> = answers.iter().collect();
    ordered.sort_by(|left, right| left.name.cmp(&right.name));

    let overridden: Vec<&str> = ordered
        .iter()
        .filter(|answer| answer.delegated.is_none())
        .map(|answer| answer.name.as_str())
        .collect();
    let label = match behind {
        Some(behind) => format!(
            "{SIGIL}partial{{{name} by {behind}: {}}}",
            overridden.join(", ")
        ),
        None => format!("{SIGIL}double{{{name}}}"),
    };
    #[expect(
        unsafe_code,
        reason = "the interface's descriptor is live for this call, as the read \
                  of its name above already relies on"
    )]
    let inherited = unsafe { (*interface).conforms() }
        .iter()
        .map(|&desc| desc as usize)
        .collect();
    let key = Key {
        interface: interface as usize,
        real: real.map_or(0, |desc| desc as usize),
        inherited,
        label,
        rows: ordered.into_iter().cloned().collect(),
    };
    if let Some(id) = doubles.id_of(&key) {
        return Ok(doubles.table.desc(id));
    }

    let mut fields = Vec::with_capacity(FIRST_METHOD_SLOT + key.rows.len());
    fields.push(RECORD_FIELD.to_owned());
    fields.push(REAL_FIELD.to_owned());
    let mut rows = Vec::with_capacity(key.rows.len());
    let mut secret_returns = Vec::new();
    for (slot, answer) in key.rows.iter().enumerate() {
        fields.push(format!("{SIGIL}{}", answer.name));
        let real = answer.delegated.as_ref();
        if real.is_some_and(|real| real.returns_secret) {
            secret_returns.push(answer.name.clone());
        }
        rows.push(nvs_runtime::MethodRow {
            name: answer.name.as_str().into(),
            code: (TRAMPOLINES[slot] as *const ()).cast(),
            arity: answer.arity,
            param_tags: answer.params,
            // Nothing spelled the row of a callable, and `MethodRow`'s own
            // docs make an empty list exactly that answer. A delegated row
            // says what the real one says.
            param_names: real.map_or_else(Default::default, |real| real.param_names.clone()),
            param_types: real.map_or_else(Default::default, |real| real.param_types.clone()),
            public: real.is_none_or(|real| real.public),
            protected: real.is_some_and(|real| real.protected),
            // Not `native`: the row is reached by
            // `nvs_ir::ir::InstKind::CallVirtual`, which transfers its
            // arguments — this module's *the rows are not native*.
            native: false,
            param_classes: real.map_or_else(Default::default, |real| real.param_classes.clone()),
            param_checks: real.map_or_else(Default::default, |real| real.param_checks.clone()),
            is_static: real.is_some_and(|real| real.is_static),
            by_reference: real.is_some_and(|real| real.by_reference),
            // A `ClassId` belongs to one table, and the real class is in
            // another one.
            declaring: None,
        });
    }
    #[expect(
        unsafe_code,
        reason = "the parent is the interface's descriptor, live for this call, \
                  and the new class's other parents are that interface's own. \
                  Only a double uses the class. A double belongs to its request, \
                  which never outlives the unit running it, and a later call \
                  makes one only when its key has these same addresses, live again"
    )]
    let id = unsafe {
        doubles
            .table
            .define_conforming(key.label.clone(), &fields, &[interface])
    };
    #[expect(
        unsafe_code,
        reason = "each row's address is the entry of `TRAMPOLINES` for the slot the \
                  row's answer is in, and it reads the receiver and the row's arity"
    )]
    unsafe {
        doubles.table.set_methods(id, rows);
    }
    doubles.table.set_secret_returns(id, secret_returns);
    doubles.keys.push((key, id));
    Ok(doubles.table.desc(id))
}

/// A fresh double of `class`, as the [`Value`] a helper answers with: its
/// ledger empty, `$real` holding `real`, and each named callable in the field
/// [`descriptor_for`] laid out for it.
///
/// Placed **by name** rather than in the order they were read, so the sort
/// that decides a double's layout lives in [`descriptor_for`] alone and a
/// caller that reads a shape's fields in source order owes nothing. A method a
/// `partial` delegates is named by no callable here and keeps the `null` its
/// slot was born with, which is what [`answered`] reads to delegate it.
///
/// Takes over `real`'s reference and each callable's, exactly as
/// [`crate::instance::build`] does — this is that same object, built against a
/// descriptor from the table above rather than from a
/// [`crate::registry::CoreClass`].
///
/// # Panics
///
/// Panics naming the method if `class` has no field for one of `answers`: the
/// layout is this module's on both sides, so a mismatch is a paste error
/// rather than anything a program can cause.
pub(crate) fn double_of(
    class: *const nvs_runtime::ClassDesc,
    real: Value,
    answers: Vec<(String, Value)>,
) -> Value {
    #[expect(
        unsafe_code,
        reason = "the descriptor is owned by the `DOUBLES` table, which a \
                  `static` never drops, so it outlives every instance made \
                  from it — `NvsObj::new`'s whole safety obligation"
    )]
    let (desc, object) = unsafe { (&*class, nvs_runtime::NvsObj::new(class)) };
    object.set_field(RECORD_SLOT, Value::array(nvs_runtime::NvsArray::new()));
    object.set_field(REAL_SLOT, real);
    for (name, callable) in answers {
        let slot = desc
            .field_slot(&format!("{SIGIL}{name}"), FIRST_METHOD_SLOT)
            .unwrap_or_else(|| panic!("{} has no field answering `{name}`", desc.name()));
        object.set_field(slot, callable);
    }
    Value::object(object)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::double<T>(object $answers): T` — a shape of callables that
    /// **is** a `T` (`rule:testing/doubles`).
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values: `crate::registry::WRITTEN_CLASS_MEMBERS` puts this member on
    /// the roster whose helper is handed a `nvs_runtime::ClassDesc`, the
    /// `array<...>` flag and an inline shape's wire contract ahead of its
    /// declared parameters, and that roster's docs own why. `$answers` is
    /// argument 3, and argument 4 has the parameter count of each method it
    /// names ([`crate::registry::ANSWERED_COUNT_MEMBERS`]). So the arity here is
    /// four more than the registry row's.
    ///
    /// **The shape's own fields are the rows, and there is no other source for
    /// them**: an interface's descriptor carries no row for a method it merely
    /// declares. A method of `T` the shape leaves out therefore publishes
    /// nothing, and a call reaching it lands on the fallback a bodiless
    /// declaration already names rather than on anything unchecked — which is
    /// this module's last paragraph, and what the checker's own refusal
    /// replaces.
    fn nvs_core_test_double(_ctx, args: [5]) {
        let interface = written_interface(args[0], "double")?;
        let given = answers_of(args[3], "double")?;
        let rows = rows_of(&given, args[4], "double")?;
        let class = descriptor_for("double", interface, None, &rows)?;
        Ok(double_of(class, Value::null(), retained(given)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::partial<T>(T $real, object $answers): T` — the double that
    /// answers what it was given and delegates the rest (`rule:testing/doubles`).
    ///
    /// Arguments 0 to 2 are [`nvs_core_test_double`]'s three, so `$real` is
    /// argument 3, `$answers` argument 4 and the parameter counts argument 5.
    ///
    /// **The delegated rows are `$real`'s**, for the reason that member's own
    /// docs give: the class behind the double is the only place the shape of a
    /// call it does not answer itself is written down. That is also why the
    /// ceiling can refuse a partial whose *real* class is fat while the
    /// interface is small — a row is published for every method behind it but
    /// an interface default it does not override, and `descriptor_for`'s
    /// message names the count it found.
    fn nvs_core_test_partial(_ctx, args: [6]) {
        let interface = written_interface(args[0], "partial")?;
        let real = args[3];
        let (_, behind) = object_of(&args[3], "partial")?;
        let given = answers_of(args[4], "partial")?;
        #[expect(
            unsafe_code,
            reason = "argument 0 is the interface's descriptor, which belongs to \
                      the compiled unit making this call and is live for it, as \
                      `descriptor_for`'s read of its name also relies on"
        )]
        let declared = unsafe { &*interface };
        let mut rows = rows_of(&given, args[5], "partial")?;
        rows.extend(delegated_rows(declared, behind, &given));
        let class = descriptor_for(
            "partial",
            interface,
            Some(std::ptr::from_ref(behind)),
            &rows,
        )?;
        #[expect(
            unsafe_code,
            reason = "this frame borrows `$real` as every helper borrows its \
                      arguments, and the double below takes over the reference \
                      this adds"
        )]
        let real = unsafe { nvs_runtime::OwnedValue::retained(real) };
        Ok(double_of(class, real.into_raw(), retained(given)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertCalled(object $double, method $method, {times?: uint,
    /// with?: array<mixed>, message?: string}): void` — the call record read
    /// after the exercise (`rule:testing/interaction-after-the-fact`).
    ///
    /// The options flatten as `rule:core-api/shape-rules` R2's bag does, so
    /// `$times` is argument 2, `$with` argument 3 and `$message` argument 4.
    ///
    /// **Nothing here holds a pointer into the record across a comparison.**
    /// `$with` is compared as [`equals`] compares, which reaches a `compareTo`
    /// the test itself wrote, and that body may call the double again — an
    /// append that grows the ledger would leave a held pointer dangling. Every
    /// read therefore re-derives the ledger from the receiver's own slot, which
    /// costs a lookup per argument compared and cannot be wrong.
    fn nvs_core_test_assert_called(ctx, args: [5]) {
        let member = "assertCalled";
        let receiver = double_receiver(args[0], member)?;
        let method = method_name(args[1], member)?;
        let mut matched = 0_usize;
        for call in 0..recorded_count(receiver, &method) {
            if arguments_match(ctx, receiver, &method, call, args[3])? {
                matched += 1;
            }
        }
        // A `times` of its own is the exact count, and no `times` is `rule:testing/interaction-after-the-fact`'s
        // plain reading of "it was called": once is enough and twice is not a
        // failure, because a test that cares how many times says so.
        let holds = match args[2].as_uint() {
            Some(times) => u64::try_from(matched).is_ok_and(|found| found == times),
            None => matched > 0,
        };
        if holds {
            return Ok(held(ctx, member));
        }
        let expected = match args[2].as_uint() {
            Some(times) => format!("{times} call(s)"),
            None => "at least one call".to_owned(),
        };
        let name = "Core\\Test::assertCalled";
        let mut detail = format!("expected {expected} to `{method}`");
        if let Some(want) = args[3].array_ptr() {
            add(&mut detail, " with ", name)?;
            // `nvs_types::testing` refuses a `secret` written here.
            arguments_shown(&mut detail, want, |_| false, name)?;
        }
        add(&mut detail, &format!(", found {matched} — the record holds "), name)?;
        record_shown(&mut detail, receiver, &method, name)?;
        Err(failed(ctx, member, &detail, args[4]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::assertNeverCalled(object $double, method $method,
    /// {message?: string}): void` — [`nvs_core_test_assert_called`]'s other
    /// half, over the same record.
    ///
    /// The ledger holds no key for a method that was never called ([`record`]),
    /// so the whole question is whether one is there; a method called and then
    /// somehow un-called is not a state the record has.
    fn nvs_core_test_assert_never_called(ctx, args: [3]) {
        let member = "assertNeverCalled";
        let receiver = double_receiver(args[0], member)?;
        let method = method_name(args[1], member)?;
        let calls = recorded_count(receiver, &method);
        if calls == 0 {
            return Ok(held(ctx, member));
        }
        let mut detail = format!("`{method}` was called {calls} time(s), the first as ");
        call_shown(&mut detail, receiver, &method, 0, "Core\\Test::assertNeverCalled")?;
        Err(failed(ctx, member, &detail, args[2]))
    }
}

/// The double behind `value`, which is the only object carrying a record to
/// read.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not an object, and a catchable
/// [`ThrownClass::Logic`] for one that is not a double: the parameter is
/// `rule:types/object-top`'s erased form, so every instance satisfies it at the
/// call site and this is where the narrower question is asked.
fn double_receiver(value: Value, member: &str) -> Result<*mut nvs_runtime::ObjHeader, Fault> {
    let (object, desc) = object_of(&value, member)?;
    if desc.field_name(RECORD_SLOT) != Some(RECORD_FIELD) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): `{}` is an ordinary object, and the record this reads is \
                 kept only by a double `{NAME}::double` or `{NAME}::partial` built",
                desc.name()
            ),
        ));
    }
    Ok(object)
}

/// The method name argument 1 carries.
///
/// # Errors
///
/// A [`Fault::fatal`] where the slot holds no text.
fn method_name(value: Value, member: &str) -> Result<String, Fault> {
    // Unreachable from source: the parameter is
    // `crate::registry::CoreTy::MethodRef`, which is admitted only as
    // `Class::method` written at the call site and folded there to that
    // method's own name, so what arrives is always a constant `string`.
    value.as_text().map(str::to_owned).ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: `{NAME}::{member}` was handed tag {} where a method reference was \
             declared",
            value.tag_byte()
        ))
    })
}

/// The calls recorded under `method`, or `None` for a method that was never
/// called — which [`record`] spells as no key at all.
fn recorded_calls(
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
) -> Option<*mut nvs_runtime::ArrayHeader> {
    let ledger = crate::instance::slot(receiver, RECORD_SLOT).array_ptr()?;
    crate::arr::borrowed(ledger)
        .get(method.as_bytes())
        .and_then(|calls| calls.array_ptr())
}

/// How many calls the record holds under `method`.
fn recorded_count(receiver: *mut nvs_runtime::ObjHeader, method: &str) -> usize {
    recorded_calls(receiver, method).map_or(0, |calls| crate::arr::borrowed(calls).count())
}

/// The arguments of one recorded call, as the array [`record`] appended.
fn recorded_call(
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    call: usize,
) -> Option<*mut nvs_runtime::ArrayHeader> {
    let calls = recorded_calls(receiver, method)?;
    crate::arr::borrowed(calls)
        .get_index(i64::try_from(call).ok()?)
        .and_then(|entry| entry.array_ptr())
}

/// One argument of one recorded call, re-derived from the receiver for the
/// reason [`nvs_core_test_assert_called`]'s docs give.
fn recorded_arg(
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    call: usize,
    index: usize,
) -> Option<Value> {
    let entry = recorded_call(receiver, method, call)?;
    crate::arr::borrowed(entry).get_index(i64::try_from(index).ok()?)
}

/// Whether recorded call `call` was made with exactly the arguments `with`
/// names, compared as `Core\Test::assertEquals` compares them.
///
/// A `with` that was not given matches every call: the assertion is then about
/// the method's name alone, which is `rule:testing/interaction-after-the-fact`'s
/// default reading.
///
/// # Errors
///
/// Whatever [`equals`] raises — two objects of different classes, a class with
/// no `compareTo`, or a `compareTo` of the test's own that threw.
fn arguments_match(
    ctx: &mut Ctx,
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    call: usize,
    with: Value,
) -> Result<bool, Fault> {
    let Some(want) = with.array_ptr() else {
        return Ok(true);
    };
    let count = crate::arr::borrowed(want).count();
    if recorded_call(receiver, method, call).map_or(0, |entry| crate::arr::borrowed(entry).count())
        != count
    {
        return Ok(false);
    }
    for index in 0..count {
        let Ok(at) = i64::try_from(index) else {
            return Ok(false);
        };
        let (Some(expected), Some(actual)) = (
            crate::arr::borrowed(want).get_index(at),
            recorded_arg(receiver, method, call, index),
        ) else {
            return Ok(false);
        };
        if !equals(ctx, actual, expected, &BY_VALUE)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Adds every call the record holds under `method` to `out`, as a failure names
/// them.
///
/// # Errors
///
/// [`add`]'s.
fn record_shown(
    out: &mut String,
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    name: &str,
) -> Result<(), Fault> {
    let count = recorded_count(receiver, method);
    if count == 0 {
        return add(out, &format!("no call to `{method}`"), name);
    }
    for call in 0..count {
        if call > 0 {
            add(out, ", ", name)?;
        }
        call_shown(out, receiver, method, call, name)?;
    }
    Ok(())
}

/// Adds one recorded call to `out`, written as the call site wrote it, with
/// [`REDACTED`] for each argument whose parameter is declared `secret`.
///
/// # Errors
///
/// [`add`]'s.
fn call_shown(
    out: &mut String,
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    call: usize,
    name: &str,
) -> Result<(), Fault> {
    add(out, method, name)?;
    add(out, "(", name)?;
    if let Some(entry) = recorded_call(receiver, method, call) {
        let secret = |index| takes_secret(receiver, method, index);
        arguments_shown(out, entry, secret, name)?;
    }
    add(out, ")", name)
}

/// Whether a type the double stands in for declares parameter `index` of
/// `method` as `secret`.
///
/// Every interface the double conforms to is asked, so the interface written at
/// the assertion does not matter. A `partial` also asks the class behind it,
/// which may declare `secret` where the interface does not.
fn takes_secret(receiver: *mut nvs_runtime::ObjHeader, method: &str, index: usize) -> bool {
    let Ok(position) = u32::try_from(index) else {
        return false;
    };
    let real = crate::instance::slot(receiver, REAL_SLOT).obj_ptr();
    [Some(receiver), real].into_iter().flatten().any(|object| {
        #[expect(
            unsafe_code,
            reason = "the double is borrowed for this call and its `$real` slot \
                      owns the other object, so both descriptors are live, and a \
                      class's parents live in the same compiled unit or in the \
                      unit running this test"
        )]
        unsafe {
            nvs_runtime::NvsObj::class_of(object)
                .as_ref()
                .is_some_and(|desc| {
                    desc.declares_secret_param(method, position)
                        || desc
                            .conforms()
                            .iter()
                            .any(|&parent| (*parent).declares_secret_param(method, position))
                })
        }
    })
}

/// Adds one argument list to `out` — a recorded call's, or the `with` option's —
/// with each entry rendered as every other failure on this class renders a
/// value, and [`REDACTED`] for each position `secret` names.
///
/// # Errors
///
/// [`add`]'s.
fn arguments_shown(
    out: &mut String,
    entry: *mut nvs_runtime::ArrayHeader,
    secret: impl Fn(usize) -> bool,
    name: &str,
) -> Result<(), Fault> {
    let entry = crate::arr::borrowed(entry);
    for index in 0..entry.count() {
        if index > 0 {
            add(out, ", ", name)?;
        }
        if secret(index) {
            add(out, REDACTED, name)?;
            continue;
        }
        let value = i64::try_from(index).ok().and_then(|at| entry.get_index(at));
        add(out, &value.map_or_else(|| "?".to_owned(), shown), name)?;
    }
    Ok(())
}

/// The interface descriptor argument 0 carries.
///
/// # Errors
///
/// A [`Fault::fatal`] where the slot holds no descriptor.
fn written_interface(value: Value, member: &str) -> Result<*const nvs_runtime::ClassDesc, Fault> {
    // Unreachable from source, because argument 0 is not a program's value:
    // `crate::registry::WRITTEN_CLASS_MEMBERS` is what puts the resolved
    // descriptor there, and a call naming no type argument is `E0442` —
    // `takes 1 type argument(s)` — before any of this runs.
    value.as_class_desc().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: `{NAME}::{member}` was called with no interface in argument 0"
        ))
    })
}

/// The object in `value` and the class it is an instance of, which is borrowed
/// for as long as `value` is.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not an object, or is one with no
/// descriptor.
fn object_of<'v>(
    value: &'v Value,
    member: &str,
) -> Result<(*mut nvs_runtime::ObjHeader, &'v nvs_runtime::ClassDesc), Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller borrows the argument, so the allocation is live, and a \
                  descriptor outlives every instance, so it is live for the borrow \
                  of `value`"
    )]
    let found = value.obj_ptr().and_then(|object| {
        unsafe { nvs_runtime::NvsObj::class_of(object).as_ref() }.map(|desc| (object, desc))
    });
    // Unreachable from source: both arguments read through here are declared —
    // `$real` as the written type itself and `$answers` as an `object` — so
    // `E0401` refuses anything that is not an instance before the call runs.
    found.ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: `{NAME}::{member}` was handed tag {} where an object was declared",
            value.tag_byte()
        ))
    })
}

/// One field of a `{ name: fn … }` argument: the method it answers, and the
/// callable answering it **borrowed** from the shape that holds it.
type Given = (String, Value);

/// Every field of the shape in `value`, in the order the shape lays them out.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not an object.
fn answers_of(value: Value, member: &str) -> Result<Vec<Given>, Fault> {
    let (object, desc) = object_of(&value, member)?;
    Ok((0..desc.field_count())
        .filter_map(|slot| {
            desc.field_name(slot)
                .map(|name| (name.to_owned(), crate::instance::slot(object, slot)))
        })
        .collect())
}

/// One [`Answer`] per field the shape gave: the method's parameter count out
/// of `counts`, and the tags its callable declares.
///
/// `counts` is the string that [`crate::registry::ANSWERED_COUNT_MEMBERS`]
/// describes, a line `name count` for each method.
///
/// # Errors
///
/// A [`Fault::fatal`] where `counts` has no number for a field, or a smaller one
/// than its callable declares. The checker refuses such a callable (`E0828`).
fn rows_of(given: &[Given], counts: Value, member: &str) -> Result<Vec<Answer>, Fault> {
    let counts = counts.as_text().unwrap_or_default();
    given
        .iter()
        .map(|(name, callable)| {
            let (taken, params) = callable_shape(*callable);
            let arity = counts
                .lines()
                .filter_map(|line| line.split_once(' '))
                .find(|(method, _)| method == name)
                .and_then(|(_, count)| count.parse::<u32>().ok())
                .filter(|&count| count >= taken)
                .ok_or_else(|| {
                    // Unreachable from source: the checker refuses such a callable (`E0828`).
                    Fault::fatal(format!(
                        "internal error: `{NAME}::{member}` was called with no parameter count \
                         that fits `{name}`"
                    ))
                })?;
            Ok(Answer {
                name: name.clone(),
                arity,
                params: untaken_as_any(params, taken),
                delegated: None,
            })
        })
        .collect()
}

/// `params` with [`nvs_runtime::CALLABLE_PARAM_TAG_ANY`] in the nibble of each
/// parameter from `taken` on: the callable does not take it, so any value may
/// be there.
fn untaken_as_any(params: u64, taken: u32) -> u64 {
    params | u64::MAX.checked_shl(taken.saturating_mul(4)).unwrap_or(0)
}

/// One [`Answer`] per method of `real`'s class that `overridden` does not name
/// — the half a `partial` forwards.
///
/// A constructor is skipped: it is not a method an interface view can name, and
/// a row for it would spend a slot against the ceiling for nothing.
///
/// **A default method of `interface` that `real`'s class does not override is
/// skipped too**, so the partial runs that interface body itself, with the
/// partial as `$this`, exactly as a plain double without that field does
/// (`rule:testing/doubles`): a call inside the body to a method the shape
/// replaces reaches the replacement. A row is the interface's default when
/// its code is the address `interface`'s own row for that name holds, which
/// is the one compiled `Interface::method` function both tables bind. A
/// default the real class overrides has another address and is delegated.
fn delegated_rows(
    interface: &nvs_runtime::ClassDesc,
    real: &nvs_runtime::ClassDesc,
    overridden: &[Given],
) -> Vec<Answer> {
    (0..real.method_count())
        .filter_map(|index| real.method_at(index))
        .filter(|row| {
            *row.name != *nvs_runtime::CONSTRUCTOR
                && !overridden.iter().any(|(name, _)| **name == *row.name)
                && !interface
                    .method_row(&row.name)
                    .is_some_and(|default| !row.is_static && default.code == row.code)
        })
        .map(|row| Answer {
            name: row.name.to_string(),
            arity: row.arity,
            params: row.param_tags,
            delegated: Some(Delegated {
                param_names: row.param_names.clone(),
                param_types: row.param_types.clone(),
                param_classes: row.param_classes.clone(),
                param_checks: row.param_checks.clone(),
                public: row.public,
                protected: row.protected,
                is_static: row.is_static,
                by_reference: row.by_reference,
                returns_secret: real.method_returns_secret(&row.name),
            }),
        })
        .collect()
}

/// What `callable` declares, as a [`nvs_runtime::MethodRow`] carries it.
///
/// `(0, 0)` for a value that is not a callable at all, which until the
/// checker's refusals land is a shape field it still admits: the row published
/// for one answers through `nvs_runtime::call_callable`, whose own refusal names
/// the value, rather than being read here as a shape it does not have.
fn callable_shape(callable: Value) -> (u32, u64) {
    let Some(object) = callable.obj_ptr() else {
        return (0, 0);
    };
    #[expect(
        unsafe_code,
        reason = "this frame borrows the shape holding this slot, so the \
                  allocation and its descriptor are live — and the two slots \
                  below are read only once the class says it is a callable's, \
                  which is what puts them in range"
    )]
    let callable_class = unsafe { nvs_runtime::NvsObj::class_of(object).as_ref() }
        .is_some_and(nvs_runtime::ClassDesc::is_callable);
    if !callable_class {
        return (0, 0);
    }
    let arity = crate::instance::slot(object, nvs_runtime::CALLABLE_ARITY_SLOT)
        .as_int()
        .unwrap_or(0);
    // The sixteenth nibble sits in the sign bit; the slot holds the same 64
    // bits either way, and only the nibbles are ever read.
    let tags = crate::instance::slot(object, nvs_runtime::CALLABLE_PARAM_TAGS_SLOT)
        .as_int()
        .unwrap_or(0);
    (
        u32::try_from(arity).unwrap_or(0),
        u64::from_ne_bytes(tags.to_ne_bytes()),
    )
}

/// `given`, with a reference taken on each callable for [`double_of`] to hand
/// over to the double's own slot.
fn retained(mut given: Vec<Given>) -> Vec<Given> {
    #[expect(
        unsafe_code,
        reason = "each value is a slot of the shape argument, which this frame \
                  borrows for the length of the call, and the double takes over \
                  the reference this adds"
    )]
    unsafe {
        for (_, callable) in &mut given {
            *callable = nvs_runtime::OwnedValue::retained(*callable).into_raw();
        }
    }
    given
}

/// The process's double classes, written once per call site and read on every
/// double built from one.
///
/// A [`Mutex`](parking_lot::Mutex) rather than [`crate::instance`]'s
/// `OnceLock<&'static ClassTable>`, because unlike that table this one is not
/// complete before it is first read: a call site becomes known the first time
/// it runs. Handing addresses out of a table that still grows is safe because
/// [`nvs_runtime::ClassTable`] boxes every descriptor it holds, so a later
/// class leaves an earlier one's address exactly where it was, and a `static`
/// is never dropped.
static DOUBLES: std::sync::OnceLock<parking_lot::Mutex<Doubles>> = std::sync::OnceLock::new();

/// [`DOUBLES`], locked.
///
/// What it guards is only ever pushed to, so the worst a panic during a build
/// leaves behind is a class no key names, and every later double goes on.
fn doubles() -> parking_lot::MutexGuard<'static, Doubles> {
    DOUBLES
        .get_or_init(|| {
            parking_lot::Mutex::new(Doubles {
                table: nvs_runtime::ClassTable::new(),
                keys: Vec::new(),
            })
        })
        .lock()
}

/// [`DOUBLES`]'s contents: the classes, and what each one was keyed by.
struct Doubles {
    /// The one table every double's class is defined in.
    table: nvs_runtime::ClassTable,
    /// One entry per class in [`Self::table`], in definition order.
    keys: Vec<(Key, nvs_runtime::ClassId)>,
}

impl Doubles {
    /// The class already defined for `key`, if this call site has run before.
    ///
    /// A linear scan over a list that is O(call sites): a program's whole test
    /// suite writes a handful of them, and a sorted index would be a second
    /// structure to keep in step with the table beside it.
    fn id_of(&self, key: &Key) -> Option<nvs_runtime::ClassId> {
        self.keys
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, id)| *id)
    }

    /// The class a partial over an instance of `real` is keyed and named by:
    /// the class behind `real` when `real` is itself a partial's class, and
    /// `real` otherwise.
    ///
    /// This is what keeps the table O(call sites) when a partial wraps a
    /// partial. Keyed by the inner partial's own class, each wrap at one call
    /// site would define a new class, and each label would contain the one
    /// before it. The rows agree either way: a partial publishes a row for
    /// every method of the class behind it, with every fact of that class's
    /// own row, and the key holds the rows.
    fn behind(&self, real: *const nvs_runtime::ClassDesc) -> *const nvs_runtime::ClassDesc {
        self.keys
            .iter()
            .find(|(key, id)| key.real != 0 && std::ptr::eq(self.table.desc(*id), real))
            .map_or(real, |(key, _)| std::ptr::with_exposed_provenance(key.real))
    }
}

/// What makes two doubles one class — the four parts this module's *one
/// descriptor per …* decision names, plus what the class read off the interface
/// when it was defined.
///
/// Each descriptor is held as the **address** it is rather than as a pointer,
/// which is the same identity and is plain `Send` data, so nothing has to be
/// said about the table beside it. [`Self::rows`] is kept in the sorted
/// order [`descriptor_for`] publishes its rows in, so two call sites writing
/// one interface's methods in two orders are one class.
///
/// [`Self::inherited`] and [`Self::label`] are what make a reused class safe.
/// A compiled unit's descriptors are freed with it, and another unit can put
/// a different interface at the same address. A class defined for the first
/// one is reused only when the live interface has the same parents and the
/// same name, so every parent address the class carries is live again.
#[derive(PartialEq, Eq)]
struct Key {
    /// The interface the double stands in for.
    interface: usize,
    /// The class a `partial` delegates to, or `0` for a plain double.
    real: usize,
    /// The interface's own parents, in its own order, as the double's class
    /// copies them.
    inherited: Vec<usize>,
    /// The class's rendered name, which carries the interface's and the real
    /// class's names.
    label: String,
    /// Every fact the class's rows were made from, in row order. A call by
    /// name is compared with the row, so two shapes whose functions declare
    /// different parameters are two classes. So are two real classes that had
    /// one address, one after the other, and whose methods differ.
    rows: Vec<Answer>,
}

/// One native entry per slot: row *i* of a double's method table is entry *i*
/// of this, which is the whole of how a trampoline knows which method it is —
/// this module's *a trampoline carries its slot in its own identity*.
///
/// One generic function and a list of its instantiations rather than
/// [`nvs_runtime::nvs_helper`] thirty-two times: a trampoline's arity is its
/// own row's and is not known until the receiver has been read, where that
/// macro takes a literal. None of these is a symbol anything resolves by name
/// — a row carries the address — so none is `#[unsafe(no_mangle)]` and
/// [`address`] has no arm for them.
const TRAMPOLINES: [nvs_runtime::NvsFn; METHOD_CEILING] = [
    trampoline::<0>,
    trampoline::<1>,
    trampoline::<2>,
    trampoline::<3>,
    trampoline::<4>,
    trampoline::<5>,
    trampoline::<6>,
    trampoline::<7>,
    trampoline::<8>,
    trampoline::<9>,
    trampoline::<10>,
    trampoline::<11>,
    trampoline::<12>,
    trampoline::<13>,
    trampoline::<14>,
    trampoline::<15>,
    trampoline::<16>,
    trampoline::<17>,
    trampoline::<18>,
    trampoline::<19>,
    trampoline::<20>,
    trampoline::<21>,
    trampoline::<22>,
    trampoline::<23>,
    trampoline::<24>,
    trampoline::<25>,
    trampoline::<26>,
    trampoline::<27>,
    trampoline::<28>,
    trampoline::<29>,
    trampoline::<30>,
    trampoline::<31>,
];

/// The native entry standing in for a double's method at slot `SLOT`.
///
/// # Safety
///
/// `ctx`, `args` and `out` are `rule:errors/propagation`'s three pointers, and
/// `args` must point at the receiver followed by as many values as that
/// receiver's row at `SLOT` declares — which is what
/// `nvs_ir::ir::InstKind::CallVirtual` writes for the row this address came
/// out of.
#[expect(
    unsafe_code,
    reason = "a `MethodRow`'s `code` is a bare address carrying the compiled \
              method ABI, so a trampoline's signature is that ABI and its \
              pointer contract cannot be expressed in the type"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
unsafe extern "C" fn trampoline<const SLOT: usize>(
    ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    // `run_helper` is told how many slots to read before the body runs, and a
    // trampoline's count is its own row's — so the receiver, which is slot 0
    // of every method call, is read here to find it. This read runs before
    // `run_helper`'s guard, so it and `answered_arity` deny every panic.
    //
    // SAFETY: the caller's contract puts the receiver at `args`.
    let receiver = unsafe { *args };
    let arity = answered_arity(receiver, SLOT);
    // SAFETY: the caller passes the three pointers of the method ABI, and
    // `args` has the receiver and as many values as the row at `SLOT` declares,
    // which `answered_arity` read from that same row.
    unsafe {
        nvs_runtime::run_helper(ctx, args, arity.saturating_add(1), out, |ctx, args| {
            answer(SLOT, ctx, args)
        })
    }
}

/// How many parameters the row at `slot` of `receiver`'s class declares — the
/// count past the receiver that [`trampoline`] was handed.
///
/// `0` for a receiver that is not an object, or whose class has no such row,
/// which leaves [`answer`] the one slot it needs in order to report either.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn answered_arity(receiver: Value, slot: usize) -> usize {
    let Some(object) = receiver.obj_ptr() else {
        return 0;
    };
    #[expect(
        unsafe_code,
        reason = "the caller transferred a reference to this object, so the \
                  allocation and its descriptor are both live for this read"
    )]
    let row = unsafe { nvs_runtime::NvsObj::class_of(object).as_ref() }
        .and_then(|desc| desc.method_at(slot));
    row.map_or(0, |row| usize::try_from(row.arity).unwrap_or(0))
}

/// A double's method at `slot`, answered: the call recorded, then the callable
/// standing in for it run — or `$real`'s own method where a `partial` left
/// this one to it.
fn answer(slot: usize, ctx: &mut Ctx, args: &[Value]) -> nvs_runtime::HelperResult {
    let outcome = answered(slot, ctx, args);
    // `nvs_ir::ir::InstKind::CallVirtual` transferred every slot, receiver
    // included, exactly as it does to the compiled method this row stands in
    // for — so this frame owes each one a release on every edge, which is
    // this module's *the rows are not native*. Everything the body passed on
    // was borrowed: `nvs_runtime::call_callable` and
    // `nvs_runtime::call_method` each retain what they pass.
    #[expect(
        unsafe_code,
        reason = "this frame holds the one reference the call site transferred \
                  for each slot, and nothing below it took that reference over"
    )]
    unsafe {
        for value in args {
            drop(nvs_runtime::OwnedValue::from_raw(*value));
        }
    }
    outcome
}

/// [`answer`]'s body, with the releases left to it.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not a double of this module's own
/// making, and the callee's own failure — propagated as [`Fault::Pending`] —
/// for a callable or a delegate that threw.
fn answered(slot: usize, ctx: &mut Ctx, args: &[Value]) -> nvs_runtime::HelperResult {
    // Unreachable from source: the address of this row was read off the
    // receiver's own descriptor, so `nvs_ir::ir::InstKind::CallVirtual` put an
    // object in slot 0 — a call on anything else resolves to no row at all.
    let receiver = args[0].obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `{NAME}` double's slot {slot} was called on tag {}",
            args[0].tag_byte()
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "the call site transferred a reference to the receiver, so \
                  the allocation and its descriptor are both live for this \
                  read"
    )]
    // Unreachable from source for the same reason: an allocation reached
    // through a row of its own class has that class.
    let desc = unsafe { nvs_runtime::NvsObj::class_of(receiver).as_ref() }.ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `{NAME}` double's slot {slot} was called on an object with no \
             class descriptor"
        ))
    })?;
    // Unreachable from source: `descriptor_for` publishes the fields and the
    // rows in one loop, so a row at this slot has a field at it.
    let method = desc
        .field_name(FIRST_METHOD_SLOT + slot)
        .and_then(|field| field.strip_prefix(SIGIL))
        .ok_or_else(|| {
            Fault::fatal(format!(
                "internal error: `{}` has no double field at slot {slot}",
                desc.name()
            ))
        })?;
    // Before the call and not after it, so a callable that throws is still a
    // call the test can assert was made.
    record(receiver, method, &args[1..]);
    let answering = crate::instance::slot(receiver, FIRST_METHOD_SLOT + slot);
    if answering.obj_ptr().is_none() {
        return delegated(ctx, receiver, method, &args[1..]);
    }
    nvs_runtime::call_callable(ctx, answering, &args[1..])
}

/// What a `partial` does with a method its shape did not override: the same
/// call on `$real`, which is `rule:classes/delegation-by-property`'s forward
/// reached without a class to declare it on.
///
/// # Errors
///
/// A [`Fault::fatal`] where there is nothing behind the double to delegate to,
/// which is [`descriptor_for`] having published a row for a method no callable
/// and no real implementation answers. The delegate's own failure otherwise.
fn delegated(
    ctx: &mut Ctx,
    receiver: *mut nvs_runtime::ObjHeader,
    method: &str,
    args: &[Value],
) -> nvs_runtime::HelperResult {
    // `rule:errors/on-limit`'s soft address, compared once per forward. A
    // partial whose real object is another partial forwards natively, and a
    // leaf method at the bottom of the chain runs no check of its own, so
    // without this compare a chain of partials deep enough runs past the
    // stack's floor and takes the process down with it.
    if nvs_runtime::stack_pointer() < ctx.stack_bounds().0 {
        return Err(Fault::thrown_as(
            ThrownClass::Recursion,
            "the call stack is too deep",
        ));
    }
    let real = crate::instance::slot(receiver, REAL_SLOT);
    // Unreachable from source: `double` publishes a row per field of the shape
    // it was given and `partial` one per method of `$real` besides, so a row
    // with no callable belongs to a double that has a `$real`.
    if real.obj_ptr().is_none() {
        return Err(Fault::fatal(format!(
            "internal error: a `{NAME}` double answers `{method}` with neither a callable nor a \
             real implementation"
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the double's `$real` slot keeps the object, and the call's own slot 0 \
                  keeps the double until `answer` releases it. The checker compared a \
                  written call with the interface, and a call by name was compared with \
                  the double's row, which has every fact of the real one (`Delegated`). \
                  The call's other slots keep each argument live"
    )]
    let called = unsafe {
        nvs_runtime::call_typed_method(ctx, real, method, args, "a `Core\\Test` partial")
    };
    called?.ok_or_else(|| {
        // Unreachable from source: the row this delegates was copied from `$real`'s own method
        // table, so its class has the method.
        Fault::fatal(format!(
            "internal error: a `{NAME}` partial delegates `{method}`, and the class behind it \
             declares no such method"
        ))
    })
}

/// Records one call under `method` on `receiver`'s [`RECORD_SLOT`] ledger —
/// `rule:testing/interaction-after-the-fact`'s record, which the assertion
/// reads afterwards.
///
/// The ledger is keyed by method name and each key holds one list per call in
/// call order, each list holding that call's arguments. A method that was
/// never called therefore has no key at all, rather than an empty list a
/// reader would have to tell from one.
///
/// **The ledger is taken out of its slot, written and put back.** A `clone` of
/// a double has the same ledger array as the original, so a write may have to
/// copy it, and the slot must then name the copy. A double nobody cloned owns
/// its ledger alone, and every append lands in place. What the recording costs
/// a call is one entry per argument, the reference each of them takes, and one
/// short string for the key.
fn record(receiver: *mut nvs_runtime::ObjHeader, method: &str, args: &[Value]) {
    let held = crate::instance::take_slot(receiver, RECORD_SLOT);
    // Unreachable from source: `double_of` and this function are the slot's
    // only writers, and both write an array.
    let Some(ledger) = held.array_ptr() else {
        crate::instance::set_slot(receiver, RECORD_SLOT, held);
        return;
    };
    #[expect(
        unsafe_code,
        reason = "`take_slot` gave this frame the slot's own reference, which the \
                  handle takes over and `set_slot` gives back"
    )]
    let mut ledger = unsafe { nvs_runtime::NvsArray::from_raw(ledger) };
    let mut entry = nvs_runtime::NvsArray::new();
    for value in args {
        #[expect(
            unsafe_code,
            reason = "this frame holds the reference the call site transferred \
                      for each slot and passes it on borrowed, so the entry \
                      below needs one of its own"
        )]
        let value = unsafe { nvs_runtime::OwnedValue::retained(*value) };
        // An `inout` argument is an address of the caller's frame under
        // `Tag::Null`. The record outlives that frame, so it gets a plain `null`.
        entry.append(if value.get().tag() == Some(nvs_runtime::Tag::Null) {
            Value::null()
        } else {
            value.into_raw()
        });
    }
    // A refusal here is the memory limit's, which has already ended the
    // request. The ledger is unchanged then, and the call is released.
    let _ = ledger.write_through(
        &[nvs_runtime::array::PathKey::Str(&nvs_runtime::NvsStr::new(
            method.as_bytes(),
        ))],
        nvs_runtime::array::PathKey::Append,
        Value::array(entry),
    );
    crate::instance::set_slot(receiver, RECORD_SLOT, Value::array(ledger));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `rule:testing/assertions-are-typed`'s equality members and their two negations — the rows that
    /// bind both subjects to one type variable, which the predicate ones beside them deliberately
    /// do not.
    fn equality_members() -> impl Iterator<Item = &'static CoreMethod> {
        CLASS.methods.iter().filter(|method| {
            matches!(
                method.name,
                "assertSame"
                    | "assertEquals"
                    | "assertEqualsDeep"
                    | "assertNotSame"
                    | "assertNotEquals"
            )
        })
    }

    /// Every assertion — every row but the four that are not one: `rule:testing/failure-ledger`'s
    /// `expectFailure`, which takes a body rather than a subject; `rule:testing/determinism-declared-on-the-test`'s
    /// `advance`, which asserts nothing at all and is the fixed clock's
    /// mutator; `rule:tooling/a-prompt-is-a-core-member`'s `answerCli`, which is the same kind of
    /// thing as `advance` — a test declaring the world its subject runs in,
    /// here the answers its prompts read; and `rule:testing/in-process-request`'s two, `request` and
    /// `serverUrl`, which are the subject rather than a claim about one and are
    /// the only rows that answer with a value.
    ///
    /// Named rather than derived, so that adding a member to this class has to
    /// answer "is this an assertion?" here instead of quietly joining or
    /// quietly escaping `rule:testing/assertions-are-typed`'s shape rules.
    fn asserting_members() -> impl Iterator<Item = &'static CoreMethod> {
        CLASS.methods.iter().filter(|method| {
            !matches!(
                method.name,
                "expectFailure"
                    | "advance"
                    | "answerCli"
                    | "request"
                    | "serverUrl"
                    | "double"
                    | "partial"
                    | "answerHttp"
                    | "tlsSession"
                    | "sentHttp"
                    | "answerSocket"
                    | "sentSocket"
                    | "run"
                    | "logs"
                    | "sentMail"
                    | "pushedJobs"
                    | "answerMail"
                    | "answerProcess"
                    | "sentCli"
            )
        })
    }

    /// `rule:testing/assertions-are-typed`'s order, which is the opposite of the one every migrated test suite
    /// was written in — so it is asserted rather than left to a reading of the
    /// rows above.
    #[test]
    fn every_assertion_is_subject_first_and_generic() {
        for method in equality_members() {
            assert_eq!(
                method.params.len(),
                3,
                "`{}` should take `$actual`, `$expected` and one options bag",
                method.name
            );
            assert!(
                matches!(method.params[0], CoreTy::Var("T"))
                    && matches!(method.params[1], CoreTy::Var("T")),
                "`{}` should bind both subjects to one type variable",
                method.name
            );
            assert!(
                matches!(method.return_ty, CoreTy::Void),
                "`{}` should answer nothing — a failure is a throw",
                method.name
            );
        }
    }

    /// `rule:testing/assertions-are-typed`'s example writes the three predicate members with no signature, so
    /// what each subject admits is this module's decision and is asserted here
    /// rather than left to a reading of the rows above — the module docs carry
    /// why each is the type it is.
    #[test]
    fn every_predicate_declares_the_one_subject_its_question_admits() {
        for method in asserting_members() {
            let admitted = match method.name {
                // A `bool`, not a `mixed` resolved through `rule:expressions/truthy-positions`'s truthy
                // table: an argument is not a condition.
                "assertTrue" | "assertFalse" => vec![CoreTy::Bool],
                // `rule:types/conversion`'s one position that admits every type.
                "assertNull" | "assertNotNull" => vec![CoreTy::Mixed],
                // `Neutral` takes `tainted` page text and refuses a `secret`,
                // which a failure would print.
                "assertContainsText" | "assertNotContainsText" => {
                    vec![CoreTy::Text(Qual::Neutral), CoreTy::Text(Qual::Neutral)]
                }
                // `null` is no text, so it is a subject and not a mistake.
                "assertHasText" | "assertNoText" => {
                    vec![CoreTy::Nullable(&CoreTy::Text(Qual::Neutral))]
                }
                // `Core\Arr::count`'s own signature, which is where a length
                // is answered for this domain.
                "assertCount" => vec![CoreTy::Array(&CoreTy::Var("T")), CoreTy::Uint],
                _ => continue,
            };
            let written = &method.params[..method.params.len() - 1];
            assert_eq!(
                format!("{written:?}"),
                format!("{admitted:?}"),
                "`{}` should take the subject its question admits",
                method.name
            );
        }
    }

    /// Every row's symbol has an address here, which is what
    /// [`crate::symbols`]' own sweep asserts across the whole registry — held
    /// once more locally so a member added above fails here rather than in a
    /// crate-wide test that names no module. `run`, `logs` and `sentMail` live
    /// in the [`run`] and [`records`] submodules, which claim their own
    /// symbols, so their addresses count as this module's.
    #[test]
    fn every_row_names_a_symbol_this_module_claims() {
        for method in CLASS.methods {
            let symbol = method.symbol;
            assert!(
                address(symbol)
                    .or_else(|| run::address(symbol))
                    .or_else(|| records::address(symbol))
                    .or_else(|| commands::address(symbol))
                    .is_some(),
                "`{}` names `{}`, which this module does not claim",
                method.name,
                method.symbol
            );
        }
    }

    /// The option `rule:testing/assertions-are-typed` writes on every assertion, and the reason it defaults to
    /// `null` rather than to an empty `string`.
    ///
    /// A member may declare options of its own ahead of it — `assertCalled`'s
    /// `times` and `with` say *which* call is being asserted about — so what is
    /// swept is that the message is there, typed, absent by default, and
    /// **last**, which is where a reader of any row on this class finds it.
    #[test]
    fn every_assertion_carries_a_message_option_that_defaults_to_absent() {
        for method in asserting_members() {
            let last = method
                .params
                .last()
                .unwrap_or_else(|| panic!("`{}` should take a subject", method.name));
            let CoreTy::Options(bag) = last else {
                panic!(
                    "`{}`'s last parameter should be an options bag",
                    method.name
                );
            };
            let message = bag
                .last()
                .unwrap_or_else(|| panic!("`{}`'s bag should hold a message", method.name));
            assert_eq!(message.name, "message");
            assert!(matches!(message.ty, CoreTy::Text(Qual::Neutral)));
            assert!(matches!(message.default, Const::Null));
        }
    }

    /// `rule:testing/determinism-declared-on-the-test`'s own row, which is not an assertion at all — so it is here rather
    /// than inside [`asserting_members`]'s sweep, and this is what says its
    /// shape is deliberate and not an omission.
    #[test]
    fn advance_takes_one_duration_and_answers_nothing() {
        let advance = CLASS
            .methods
            .iter()
            .find(|method| method.name == "advance")
            .expect("`rule:testing/determinism-declared-on-the-test`'s mutator is registered");
        assert_eq!(advance.names, &["by"]);
        // No `{message?:}` bag: `rule:testing/assertions-are-typed`'s option labels the two sides of a
        // comparison, and there is no comparison here to label.
        assert!(
            matches!(advance.params, [CoreTy::Instance(name)] if *name == crate::time::DURATION_NAME)
        );
        assert!(matches!(advance.return_ty, CoreTy::Void));
    }

    /// The far end of the fixed clock, asserted on both sides: a move onto the
    /// last instant an `Instant` can hold is taken, a move one nanosecond past
    /// it throws and leaves the clock where it was. The largest `Duration`,
    /// repeated, meets the same end in both directions — the path that used to
    /// reach `jiff`'s unchecked constructor, which `time::instant_at_nanos`'s
    /// doc comment explains.
    // covers: Core\Test::advance
    #[test]
    fn advance_stops_at_the_last_instant_and_keeps_the_clock_it_refused_to_move() {
        const NANOS_PER_SECOND: i128 = 1_000_000_000;
        // `9999-12-30T22:00:00.999999999Z` and `-9999-01-02T01:59:59Z`.
        const LAST: i128 = 253_402_207_200 * NANOS_PER_SECOND + 999_999_999;
        const FIRST: i128 = -377_705_023_201 * NANOS_PER_SECOND;
        fn step(ctx: &mut Ctx, nanos: i64) -> bool {
            let by = crate::time::duration_of(nanos);
            let answered = nvs_runtime::call(nvs_core_test_advance::HELPER, ctx, &[by]);
            dropped(by);
            match answered {
                Ok(null) => {
                    dropped(null);
                    true
                }
                Err(_) => {
                    let why = ctx.take_pending().expect("a refused move says why");
                    assert!(
                        why.contains("outside the range an `Instant` can hold"),
                        "{why}"
                    );
                    false
                }
            }
        }

        let mut ctx = Ctx::buffered();
        ctx.set_fixed_clock(LAST - 1);
        assert!(
            step(&mut ctx, 1),
            "the last instant is one a clock can show"
        );
        assert_eq!(ctx.fixed_clock(), Some(LAST));
        assert!(!step(&mut ctx, 1), "one nanosecond past it is not");
        assert_eq!(
            ctx.fixed_clock(),
            Some(LAST),
            "a refused move leaves the clock"
        );

        for (direction, end) in [(i64::MAX, LAST), (-i64::MAX, FIRST)] {
            ctx.set_fixed_clock(0);
            let mut moves: i128 = 0;
            while step(&mut ctx, direction) {
                moves += 1;
            }
            let reached = moves * i128::from(direction);
            assert_eq!(
                moves,
                end / i128::from(direction),
                "every move that fits is taken"
            );
            assert_eq!(
                ctx.fixed_clock(),
                Some(reached),
                "and the one that does not fit is not"
            );
        }
    }

    /// `answerHttp`'s status, asserted on both sides: the floor and the ceiling
    /// are registered, one past either throws. An answer that throws adds no
    /// row, so refused answers alone leave the test on the network rather than
    /// arming a table with nothing in it — and an answer naming both `json` and
    /// `body` is refused the same way.
    // covers: Core\Test::answerHttp
    #[test]
    fn answer_http_takes_every_status_a_status_line_carries_and_a_refused_answer_arms_nothing() {
        fn answer(ctx: &mut Ctx, url: &str, status: u64, json: Value) -> Result<(), String> {
            let args = [
                APPLICATION,
                Value::text(url),
                Value::uint(status),
                json,
                Value::text("ok"),
                Value::array(nvs_runtime::NvsArray::new()),
                Value::null(),
            ];
            let answered = nvs_runtime::call(nvs_core_test_answer_http::HELPER, ctx, &args);
            for arg in args {
                dropped(arg);
            }
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a refused answer says why")
                    .into_owned()),
            }
        }
        const URL: &str = "https://api.example.com/";

        let mut ctx = Ctx::buffered();
        for status in [STATUS_FLOOR - 1, STATUS_CEILING + 1, u64::MAX] {
            let why = answer(&mut ctx, URL, status, Value::unset())
                .expect_err("a status line carries three digits");
            assert!(
                why.contains(&format!("between {STATUS_FLOOR} and {STATUS_CEILING}")),
                "{why}"
            );
        }
        let why = answer(&mut ctx, URL, 200, Value::uint(1)).expect_err("one body, two spellings");
        assert!(why.contains("two spellings of one body"), "{why}");
        assert!(
            !ctx.faked_http_mut().is_armed(),
            "a refused answer registers no row"
        );

        for status in [STATUS_FLOOR, STATUS_CEILING] {
            let url = format!("{URL}{status}");
            answer(&mut ctx, &url, status, Value::unset()).expect("a status a line can carry");
            let row = ctx
                .faked_http_mut()
                .answer_for(&url)
                .expect("the row just registered");
            assert_eq!(u64::from(row.status), status);
            assert_eq!(row.body, b"ok");
        }
        assert!(ctx.faked_http_mut().is_armed());
    }

    /// The prepared word of a call in the application's own code.
    const APPLICATION: Value = Value::int(crate::config::PREPARED_APPLICATION);

    /// The four members that replace the outside world throw in a served
    /// request and arm nothing there, and a test's own request may call them.
    /// In a command-line program they throw without the application's word, as
    /// the two members that return what the program sent do.
    // covers: Core\Test::answerHttp, Core\Test::answerSocket, Core\Test::tlsSession, Core\Test::answerCli
    #[test]
    fn the_members_that_replace_the_outside_world_throw_in_a_served_request() {
        fn refused(ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]) -> Option<String> {
            let answered = nvs_runtime::call(member, ctx, args);
            match answered {
                Ok(value) => {
                    dropped(value);
                    None
                }
                Err(_) => Some(ctx.take_pending().expect("a refusal says why").into_owned()),
            }
        }
        let mut served = Ctx::buffered();
        served.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        let url = Value::text("https://api.example.com/");
        let none = Value::array(nvs_runtime::NvsArray::new());
        let http = [
            APPLICATION,
            url,
            Value::uint(200),
            Value::unset(),
            Value::text("ok"),
            none,
            Value::null(),
        ];
        let socket = [APPLICATION, url, none, Value::unset()];
        let mut tls = [Value::unset(); 7];
        tls[0] = APPLICATION;
        let script = [APPLICATION, none];
        let calls: [(&str, nvs_runtime::Helper, &[Value]); 4] = [
            ("answerHttp", nvs_core_test_answer_http::HELPER, &http),
            ("answerSocket", nvs_core_test_answer_socket::HELPER, &socket),
            ("tlsSession", nvs_core_test_tls_session::HELPER, &tls),
            ("answerCli", nvs_core_test_answer_cli::HELPER, &script),
        ];
        for (name, member, args) in calls {
            let why = refused(&mut served, member, args)
                .unwrap_or_else(|| panic!("`{name}` throws in a served request"));
            assert!(why.contains(&format!("Core\\Test::{name}")), "{why}");
            assert!(why.contains("A server does not run it."), "{why}");
        }
        assert!(
            !served.faked_http_mut().is_armed(),
            "a refused call arms nothing"
        );

        let mut command = Ctx::buffered();
        let sent: [(&str, nvs_runtime::Helper, &[Value]); 2] = [
            ("sentHttp", nvs_core_test_sent_http::HELPER, &[APPLICATION]),
            (
                "sentSocket",
                nvs_core_test_sent_socket::HELPER,
                &[APPLICATION],
            ),
        ];
        for (name, member, args) in calls.into_iter().chain(sent) {
            let mut package = args.to_vec();
            package[0] = Value::int(crate::regex::PREPARED_NONE);
            let why = refused(&mut command, member, &package)
                .unwrap_or_else(|| panic!("`{name}` throws in a package"));
            assert!(why.contains("only the application's own code"), "{why}");
            assert!(why.contains(&format!("Core\\Test::{name}")), "{why}");
        }
        assert!(
            !command.faked_http_mut().is_armed() && !command.has_scripted_answer(),
            "a package's call arms nothing"
        );

        served.set_test_records(nvs_runtime::test_records::TestRecords::new());
        assert_eq!(
            refused(&mut served, nvs_core_test_answer_http::HELPER, &http),
            None
        );
        assert!(
            served.faked_http_mut().is_armed(),
            "a test's request arms the table"
        );
        for arg in [url, none, http[4]] {
            dropped(arg);
        }
    }

    /// `answerSocket`'s frames keep the kind each element was written as and
    /// the order they were written in, and the protocol option reaches the
    /// peer. A peer with no frames still arms the table, and the selection
    /// agrees with `answerHttp`'s: exact first, then the longest prefix.
    // covers: Core\Test::answerSocket
    #[test]
    fn answer_socket_keeps_each_frame_kind_in_order_and_selects_exact_before_the_longest_prefix() {
        use nvs_runtime::SocketFrame::{Bytes, Text};

        fn peer(
            ctx: &mut Ctx,
            url: &str,
            frames: &[nvs_runtime::SocketFrame],
            protocol: Option<&str>,
        ) {
            let mut list = nvs_runtime::NvsArray::new();
            for frame in frames {
                list.append(match frame {
                    Text(text) => Value::text(text),
                    Bytes(octets) => Value::bytes(nvs_runtime::NvsStr::new(octets)),
                });
            }
            let args = [
                APPLICATION,
                Value::text(url),
                Value::array(list),
                protocol.map_or_else(Value::null, Value::text),
            ];
            let answered = nvs_runtime::call(nvs_core_test_answer_socket::HELPER, ctx, &args)
                .expect("every peer a program can write is registered");
            dropped(answered);
            for arg in args {
                dropped(arg);
            }
        }
        fn kinds(ctx: &mut Ctx, url: &str) -> Vec<String> {
            ctx.faked_http_mut()
                .socket_for(url)
                .expect("a peer answers this URL")
                .frames
                .iter()
                .map(|frame| match frame {
                    Text(text) => format!("text {text}"),
                    Bytes(octets) => format!("bytes {}", octets.len()),
                })
                .collect()
        }

        let mut ctx = Ctx::buffered();
        peer(&mut ctx, "wss://feed.example.com/quiet", &[], None);
        assert!(
            ctx.faked_http_mut().is_armed(),
            "a peer with nothing to say still takes the test off the network"
        );
        assert!(kinds(&mut ctx, "wss://feed.example.com/quiet").is_empty());

        peer(
            &mut ctx,
            "wss://feed.example.com/*",
            &[Text("any".into())],
            None,
        );
        peer(
            &mut ctx,
            "wss://feed.example.com/prices/*",
            &[Text("prefix".into())],
            None,
        );
        peer(
            &mut ctx,
            "wss://feed.example.com/prices/live",
            &[
                Text("ready".into()),
                Bytes(vec![0, 1, 0xff]),
                Text("done".into()),
            ],
            Some("prices.v2"),
        );
        assert_eq!(
            kinds(&mut ctx, "wss://feed.example.com/prices/live"),
            ["text ready", "bytes 3", "text done"],
            "the exact URL wins, and its frames keep their kind and order"
        );
        let chosen = ctx
            .faked_http_mut()
            .socket_for("wss://feed.example.com/prices/live")
            .and_then(|peer| peer.protocol.clone());
        assert_eq!(chosen.as_deref(), Some("prices.v2"));
        assert_eq!(
            kinds(&mut ctx, "wss://feed.example.com/prices/old"),
            ["text prefix"],
            "the longest prefix wins among prefixes"
        );
        assert_eq!(kinds(&mut ctx, "wss://feed.example.com/news"), ["text any"]);
        assert!(
            ctx.faked_http_mut()
                .socket_for("wss://other.example.com/")
                .is_none(),
            "a URL no peer names is answered by none"
        );
    }

    /// `rule:testing/failure-ledger`'s own row, which is deliberately not shaped like `rule:testing/assertions-are-typed`'s: it takes the
    /// body whose failure is expected and nothing else — no `{message?:}`,
    /// because what it reports on is the ledger rather than a comparison, and
    /// no subject, because there is nothing being compared.
    #[test]
    fn expect_failure_takes_one_callable_and_answers_nothing() {
        let member = CLASS
            .methods
            .iter()
            .find(|method| method.name == "expectFailure")
            .expect("`rule:testing/failure-ledger`'s member is registered");
        assert!(matches!(
            member.params,
            [CoreTy::CallableSig(params, ret)]
                if params.is_empty() && matches!(ret, CoreTy::Mixed)
        ));
        assert!(matches!(member.return_ty, CoreTy::Void));
        // It is one of the rows that assert nothing about a subject — this,
        // `rule:testing/determinism-declared-on-the-test`'s `advance`, `rule:tooling/a-prompt-is-a-core-member`'s
        // `answerCli`, `rule:testing/in-process-request`'s `request` and `serverUrl`,
        // `rule:testing/an-outbound-call-is-answered-from-a-table`'s
        // `answerHttp`, `tlsSession` and `sentHttp`, and
        // `rule:testing/an-outbound-socket-is-answered-by-a-scripted-peer`'s
        // `answerSocket` and `sentSocket`, `answerMail`, which sets up the
        // next send's failure, and `rule:testing/doubles`'s
        // `double` and `partial`, which build a subject rather than claiming
        // anything about one, and `rule:testing/a-test-runs-a-command`'s `run`
        // and `rule:testing/a-test-reads-its-logs-and-mail`'s `logs`,
        // `sentMail` and `pushedJobs`, and `answerProcess` and `sentCli`, which
        // answer a command and read the commands a test ran — and [`asserting_members`]
        // names each of them by hand. This count is what makes adding a member
        // to this class have to answer "is it an assertion?": a new row joins
        // `rule:testing/assertions-are-typed`'s shape sweep unless it is listed
        // there, and listing it moves this number.
        assert_eq!(asserting_members().count(), CLASS.methods.len() - 19);
        assert_eq!(equality_members().count(), 5);
    }

    /// `Core\Test::request`'s argument slots for `verb` and `target`, with
    /// `mount`, `captures` and every other option at the default an omitting
    /// call site passes. One home, so an option added to [`REQUEST_OPTIONS`]
    /// moves this and no test.
    fn request_args(
        verb: &str,
        target: &str,
        mount: &str,
        captures: nvs_runtime::NvsArray,
    ) -> Vec<Value> {
        vec![
            Value::int(crate::router::method_case(verb).expect("a verb the roster names")),
            Value::text(target),
            Value::array(nvs_runtime::NvsArray::new()),
            Value::null(),
            Value::text(mount),
            Value::array(captures),
            Value::array(nvs_runtime::NvsArray::new()),
            Value::null(),
            Value::null(),
            Value::unset(),
            Value::null(),
            Value::null(),
            Value::null(),
            Value::null(),
        ]
    }

    /// The release a compiled call site owes for a value a member answered.
    fn dropped(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the member transferred exactly the one reference it answered"
        )]
        // SAFETY: a member's answer carries a reference of its own, and this
        // driver is the caller that would otherwise hold it.
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// `Core\Test::request`'s bag reaches the program as the request's own
    /// headers and body — `rule:testing/in-process-request`'s second paragraph,
    /// which promises a synthetic request's input arrives exactly as an arrived
    /// one's does.
    ///
    /// Asserted through `Core\Request`'s own members rather than off the spec,
    /// because what the bag is worth is what the program under test reads back.
    /// The body is not UTF-8 on purpose: it is the body a `.nvst` case cannot
    /// write for itself — a case file crosses as text — and the one
    /// `Core\Request::bytes` exists for.
    ///
    /// The derived field lines are the other half. `content-length` is the
    /// spec's, written because the bag wrote neither it nor a `content-type`,
    /// and `x-signature` is the bag's own, spelled as the program wrote it.
    #[test]
    fn a_synthetic_request_carries_its_headers_and_body_into_the_program() {
        const BODY: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

        let mut headers = nvs_runtime::NvsArray::new();
        headers.set(
            nvs_runtime::NvsStr::new(b"X-Signature"),
            Value::text("t=1,v1=deadbeef"),
        );
        // The slots the ABI hands a member, of which this reading uses the bag's
        // alone: the verb is the caller's `verb_of` and the target is a
        // parameter rather than a slot. The rest are `mount`, `captures`,
        // `cookies`, `clientIp`, `scheme`, the four other body keys and
        // `mountName`, written as the defaults an omitting call site passes,
        // which describe a request served at the root from no address over
        // `http`.
        let args = [
            Value::int(0),
            Value::text("/hooks?since=2"),
            Value::array(headers),
            Value::bytes(nvs_runtime::NvsStr::new(BODY)),
            Value::text(""),
            Value::array(nvs_runtime::NvsArray::new()),
            Value::array(nvs_runtime::NvsArray::new()),
            Value::null(),
            Value::null(),
            Value::unset(),
            Value::null(),
            Value::null(),
            Value::null(),
            Value::null(),
        ];
        let mut ctx = Ctx::buffered();
        let described = described(&mut ctx, "POST", "/hooks?since=2", &args)
            .expect("this bag is what the row declares");
        ctx.set_inbound(described.build());

        let read = |ctx: &mut Ctx, member, arguments: &[Value]| -> Vec<u8> {
            let answered = nvs_runtime::call(member, ctx, arguments)
                .expect("this request carries what it was described with");
            let octets = answered
                .as_bytes()
                .or_else(|| answered.as_text().map(str::as_bytes))
                .expect("every reader here answers a string or a `bytes`")
                .to_vec();
            dropped(answered);
            octets
        };

        assert_eq!(
            read(
                &mut ctx,
                crate::request::nvs_core_request_bytes::HELPER,
                &[]
            ),
            BODY,
            "the bag's body is the request's body, octet for octet"
        );
        let signature = Value::text("x-signature");
        assert_eq!(
            read(
                &mut ctx,
                crate::request::nvs_core_request_header::HELPER,
                &[signature]
            ),
            b"t=1,v1=deadbeef",
            "and its header is a field line the program reads back under that name"
        );
        dropped(signature);
        let length = Value::text("content-length");
        assert_eq!(
            read(
                &mut ctx,
                crate::request::nvs_core_request_header::HELPER,
                &[length]
            ),
            b"8",
            "with the length derived from the body, since the bag declared none"
        );
        dropped(length);
        let since = Value::text("since");
        assert_eq!(
            read(
                &mut ctx,
                crate::request::nvs_core_request_query_parameter::HELPER,
                &[since]
            ),
            b"2",
            "and the target's query is split from its path exactly as the door splits one"
        );
        dropped(since);
        // `described` borrows the slots, so the ones that own memory are
        // released here.
        args[1..=6].iter().copied().for_each(dropped);
    }

    /// `assertEquals`, `assertNotEquals` and `assertCalled` all compare through
    /// [`equals`], which throws for two classes before a `compareTo` runs.
    // covers: Core\Test::assertEquals, Core\Test::assertNotEquals
    #[test]
    fn one_class_order_assert_equals_throws_for_two_classes() {
        use crate::ordering::tests::{Ordered, assert_refused};

        let classes = Ordered::new();
        let mut ctx = Ctx::new(nvs_runtime::OutputSink::Sink);
        let price = classes.object(classes.price);
        for other in [classes.label, classes.sale] {
            let other = classes.object(other);
            for member in [&BY_VALUE, &BY_VALUE_NEGATED] {
                assert_refused(
                    equals(&mut ctx, price.get(), other.get(), member),
                    member.name,
                );
                assert_refused(
                    equals(&mut ctx, other.get(), price.get(), member),
                    member.name,
                );
            }
        }
        assert_eq!(Ordered::runs(), 0, "no `compareTo` ran");
        let twin = classes.object(classes.price);
        assert!(matches!(
            equals(&mut ctx, price.get(), twin.get(), &BY_VALUE),
            Ok(true)
        ));
        assert_eq!(Ordered::runs(), 1, "one class runs its `compareTo`");
    }

    /// The `int` [`answering`] hands back, so a call that reached the callable
    /// is told from one that did not.
    const ANSWERED: i64 = 7;

    /// A callable's `invoke`, hand-written: it sweeps the references
    /// `nvs_runtime::call_callable` retained for it — itself and its one
    /// parameter — and answers [`ANSWERED`].
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes exactly the callable and one parameter, \
                  each retained for this callee to release, and the result \
                  pointer is one value wide"
    )]
    unsafe extern "C" fn answering(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        unsafe {
            for slot in 0..2 {
                drop(nvs_runtime::OwnedValue::from_raw(*args.add(slot)));
            }
            out.write(Value::int(ANSWERED));
        }
        nvs_runtime::OK
    }

    /// A callable value of one parameter whose body is [`answering`].
    ///
    /// `nvs_runtime::call_callable` reads exactly four things off a callable —
    /// its class's `ClassTable::set_callable` bit, its arity slot, its
    /// parameter-tag slot and its `invoke`'s address — so a test in this crate
    /// can hand a double a `callable` with no compiler in front of it. The
    /// table is made once per test thread, and [`ANSWERING_TABLE`] frees it
    /// when the thread ends: a descriptor's *address* is its identity and it
    /// must outlive every instance made from it, and every test releases its
    /// callables before it returns.
    fn callable_of() -> Value {
        let (table, id) = ANSWERING_TABLE
            .with(|(table, id)| (std::ptr::from_ref::<nvs_runtime::ClassTable>(table), *id));
        #[expect(
            unsafe_code,
            reason = "the table is boxed in `ANSWERING_TABLE`, which frees it only \
                      when this thread ends, and every value made from it is \
                      released before the test returns"
        )]
        let table: &'static nvs_runtime::ClassTable = unsafe { &*table };
        #[expect(
            unsafe_code,
            reason = "the table above outlives every instance made from it — \
                      `NvsObj::new`'s whole obligation"
        )]
        let object = unsafe { nvs_runtime::NvsObj::new(table.desc(id)) };
        object.set_field(nvs_runtime::CALLABLE_ARITY_SLOT, Value::int(1));
        object.set_field(
            nvs_runtime::CALLABLE_PARAM_TAGS_SLOT,
            Value::int(i64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY)),
        );
        Value::object(object)
    }

    thread_local! {
        /// The class table [`callable_of`] makes its values from, freed when
        /// the test thread ends.
        static ANSWERING_TABLE: (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId) =
            answering_table();
    }

    /// The one-class table of a `callable` whose `invoke` is [`answering`].
    fn answering_table() -> (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId) {
        let mut table = nvs_runtime::ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: nvs_runtime::CALLABLE_INVOKE.into(),
                    code: (answering as *const ()).cast(),
                    arity: 1,
                    param_tags: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        table.set_callable(id);
        (Box::new(table), id)
    }

    /// A double's class is reused only when the live interface has the parents
    /// the class copied. The stale entry here stands for a class defined under
    /// a unit that was freed, whose interface address another unit now holds:
    /// it is passed over, and the class handed out names only live parents.
    // covers: Core\Test::double
    #[test]
    fn a_double_class_is_reused_only_over_the_parents_the_live_interface_has() {
        let mut unit = nvs_runtime::ClassTable::new();
        let parent = unit.define("Reachable", &[] as &[&str], &[]);
        let id = unit.define("Pager", &[] as &[&str], &[parent]);
        let interface = unit.desc(id);
        let answers = [Answer {
            name: "page".to_owned(),
            arity: 1,
            params: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
            delegated: None,
        }];

        let stale = {
            let mut doubles = doubles();
            let stale = doubles
                .table
                .define("a class of a freed unit", &[] as &[&str], &[]);
            doubles.keys.push((
                Key {
                    interface: interface as usize,
                    real: 0,
                    inherited: vec![usize::MAX],
                    label: format!("{SIGIL}double{{Pager}}"),
                    rows: answers.to_vec(),
                },
                stale,
            ));
            doubles.table.desc(stale)
        };

        let class = descriptor_for("double", interface, None, &answers)
            .expect("one method is well under the ceiling");
        assert!(
            !std::ptr::eq(class, stale),
            "a key whose parents the live interface does not have is passed over"
        );
        #[expect(
            unsafe_code,
            reason = "the `DOUBLES` table is a `static` and the unit above lives \
                      until the test returns, so every descriptor here is live"
        )]
        let (is_interface, is_parent) = unsafe {
            (
                (*class).conforms_to(interface),
                (*class).conforms_to(unit.desc(parent)),
            )
        };
        assert!(
            is_interface && is_parent,
            "the class names the live parents"
        );
        assert!(
            std::ptr::eq(
                class,
                descriptor_for("double", interface, None, &answers).expect("the same method")
            ),
            "a key the live interface matches is reused"
        );
    }

    /// Two shapes that name one method and declare different parameters are two
    /// classes, because a call passes the arguments the class's row counts.
    // covers: Core\Test::double
    #[test]
    fn a_double_class_is_reused_only_for_the_parameters_its_functions_declare() {
        let mut unit = nvs_runtime::ClassTable::new();
        let id = unit.define("Greeter", &[] as &[&str], &[]);
        let interface = unit.desc(id);
        let class = |arity: u32, params: u64| {
            let answers = [Answer {
                name: "greet".to_owned(),
                arity,
                params,
                delegated: None,
            }];
            descriptor_for("double", interface, None, &answers)
                .expect("one method is well under the ceiling")
        };

        let any = u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY);
        let without = class(0, 0);
        let with = class(1, any);
        assert!(!std::ptr::eq(without, with), "the parameters differ");
        assert!(std::ptr::eq(with, class(1, any)), "one shape is one class");
    }

    /// `rule:testing/interaction-after-the-fact`'s record, over the trampoline
    /// that writes it: two calls reaching a double leave two entries under the
    /// method's own name, each holding that call's arguments.
    ///
    /// Driven through `nvs_runtime::call_method`, which is the route
    /// `nvs_ir::ir::InstKind::CallVirtual` takes — so what is asserted is the
    /// row a compiled call site finds and the transfer it makes, rather than a
    /// trampoline called directly with slots nothing owned.
    // covers: Core\Test::double
    #[test]
    fn a_double_records_every_call_it_answers() {
        let mut interface = nvs_runtime::ClassTable::new();
        let id = interface.define("Mailer", &[] as &[&str], &[]);
        let class = descriptor_for(
            "double",
            interface.desc(id),
            None,
            &[Answer {
                name: "send".to_owned(),
                arity: 1,
                params: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                delegated: None,
            }],
        )
        .expect("one method is well under the ceiling");

        let mut ctx = Ctx::buffered();
        let double = double_of(
            class,
            Value::null(),
            vec![("send".to_owned(), callable_of())],
        );
        for recipient in ["a@example.test", "b@example.test"] {
            let to = Value::text(recipient);
            let answered = nvs_runtime::call_method(&mut ctx, double, "send", &[to], "a test")
                .expect("the trampoline answers")
                .expect("`send` is a row of the double's own class");
            assert_eq!(
                answered.as_int(),
                Some(ANSWERED),
                "the callable the shape gave is what answered the call"
            );
            dropped(to);
        }

        let held = crate::instance::slot(
            double.obj_ptr().expect("a double is an object"),
            RECORD_SLOT,
        );
        let ledger = crate::arr::borrowed(held.array_ptr().expect("the ledger is an array"));
        assert_eq!(ledger.count(), 1, "one key, for the one method called");
        let under = ledger.get(b"send").expect("keyed by the method's own name");
        let calls = crate::arr::borrowed(under.array_ptr().expect("a list of calls"));
        assert_eq!(
            calls.count(),
            2,
            "one entry per call, and neither is merged"
        );
        for (index, expected) in ["a@example.test", "b@example.test"].iter().enumerate() {
            let entry = calls
                .get_index(i64::try_from(index).expect("a test-sized index"))
                .expect("a call, in the order it was made");
            let entry = crate::arr::borrowed(entry.array_ptr().expect("a list of arguments"));
            assert_eq!(entry.count(), 1, "the one argument `send` declares");
            let argument = entry.get_index(0).expect("the argument itself");
            assert_eq!(
                argument.as_text(),
                Some(*expected),
                "recorded as the value the call site passed"
            );
        }
        dropped(double);
    }

    /// A partial publishes a delegated row for every method of the class
    /// behind it that its shape does not answer, and none for the constructor,
    /// for a method the shape overrides or for an interface default the class
    /// does not override. Each delegated row keeps the real
    /// method's arity, and the rows together build a descriptor.
    // covers: Core\Test::partial
    #[test]
    fn a_partial_delegates_every_real_method_its_shape_leaves_out() {
        // One address for every row, as a compiled table copies one function's
        // address into each table that binds it. Two casts of `answering` need
        // not give the same address, and under Miri they do not.
        let code = (answering as *const ()).cast();
        let row = |name: &str, arity: u32| -> nvs_runtime::MethodRow {
            nvs_runtime::MethodRow {
                name: name.into(),
                code,
                arity,
                param_tags: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                param_names: Default::default(),
                param_types: Default::default(),
                public: true,
                protected: false,
                native: false,
                param_classes: Default::default(),
                param_checks: Default::default(),
                is_static: false,
                by_reference: false,
                declaring: None,
            }
        };

        let mut table = nvs_runtime::ClassTable::new();
        let interface = table.define("Prices", &[] as &[&str], &[]);
        let real = table.define("Table", &["base"], &[interface]);
        // `label` is a default of the interface that `Table` does not
        // override: both rows hold the same code, so no row delegates it.
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(interface, vec![row("label", 0)]);
        }
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                real,
                vec![
                    row(nvs_runtime::CONSTRUCTOR, 1),
                    row("rate", 1),
                    row("total", 1),
                    row("currency", 0),
                    row("label", 0),
                ],
            );
        }
        #[expect(
            unsafe_code,
            reason = "the table above lives until the test returns, and so do \
                      both descriptors"
        )]
        let (declared, behind) = unsafe { (&*table.desc(interface), &*table.desc(real)) };

        let given: Vec<Given> = vec![("total".to_owned(), Value::null())];
        let delegated = delegated_rows(declared, behind, &given);
        let mut names: Vec<(&str, u32)> = delegated
            .iter()
            .map(|answer| (answer.name.as_str(), answer.arity))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [("currency", 0), ("rate", 1)],
            "every real method but the constructor, the overridden one and the \
             interface default the real class does not override"
        );
        assert!(
            delegated.iter().all(|answer| answer.delegated.is_some()),
            "a row the shape did not answer forwards to the real object"
        );

        let counts = Value::text("total 1\n");
        let mut rows = rows_of(&given, counts, "partial").expect("a count for `total`");
        let other = Value::text("rate 1\n");
        assert!(
            rows_of(&given, other, "partial").is_err(),
            "a method with no count is refused"
        );
        dropped(other);
        assert!(
            rows.iter().all(|answer| answer.delegated.is_none()),
            "an overridden method answers from its own callable"
        );
        rows.extend(delegated);
        let first = descriptor_for(
            "partial",
            table.desc(interface),
            Some(std::ptr::from_ref(behind)),
            &rows,
        )
        .expect("three methods are well under the ceiling");

        // A partial whose real object is that partial, overriding the same
        // method, is the same class, so a loop that wraps a partial again and
        // again defines one class and not one per wrap.
        #[expect(
            unsafe_code,
            reason = "the `DOUBLES` table is a `static`, so the class it \
                      defined lives for the rest of the process"
        )]
        let inner = unsafe { &*first };
        let mut again = rows_of(&given, counts, "partial").expect("a count for `total`");
        dropped(counts);
        again.extend(delegated_rows(declared, inner, &given));
        let wrapped = descriptor_for("partial", table.desc(interface), Some(first), &again)
            .expect("the same three methods");
        assert!(
            std::ptr::eq(first, wrapped),
            "a partial of a partial is keyed by the class behind the inner one"
        );
    }

    /// `sentSocket` returns one `Core\Socket\Message` per recorded frame,
    /// oldest first. A text frame fills the `text` slot and a binary frame the
    /// `bytes` slot, and the other slot is `null`. Before any frame the list is
    /// empty, and reading it twice returns the same frames both times.
    // covers: Core\Test::sentSocket
    #[test]
    fn sent_socket_returns_one_message_per_frame_in_the_order_they_were_sent() {
        use nvs_runtime::SocketFrame::{Bytes, Text};

        fn sent(ctx: &mut Ctx) -> Vec<String> {
            let answered =
                nvs_runtime::call(nvs_core_test_sent_socket::HELPER, ctx, &[APPLICATION])
                    .expect("reading the record cannot fail");
            let list = crate::arr::borrowed(answered.array_ptr().expect("a list of messages"));
            let mut seen = Vec::new();
            let mut index = 0_i64;
            while let Some(message) = list.get_index(index) {
                let object = message.obj_ptr().expect("a `Core\\Socket\\Message`");
                let text = crate::instance::slot(object, 1);
                let bytes = crate::instance::slot(object, 2);
                seen.push(match (text.as_text(), bytes.as_bytes()) {
                    (Some(text), None) => format!("text {text}"),
                    (None, Some(octets)) => format!("bytes {octets:?}"),
                    _ => panic!("exactly one of `text` and `bytes` is filled"),
                });
                index += 1;
            }
            dropped(answered);
            seen
        }

        let mut ctx = Ctx::buffered();
        assert!(sent(&mut ctx).is_empty(), "nothing was sent yet");

        ctx.faked_http_mut()
            .record_frame(Text("subscribe mug".into()));
        ctx.faked_http_mut().record_frame(Bytes(vec![0, 1, 0xff]));
        ctx.faked_http_mut().record_frame(Text("bye".into()));
        let expected = ["text subscribe mug", "bytes [0, 1, 255]", "text bye"];
        assert_eq!(
            sent(&mut ctx),
            expected,
            "each frame keeps its kind and its place"
        );
        assert_eq!(
            sent(&mut ctx),
            expected,
            "reading the record does not consume it"
        );
    }

    /// `sentHttp` returns one `Core\Test\SentRequest` per recorded call, oldest
    /// first, with the verb as its `Core\Http\Method` case, the URL unchanged,
    /// the headers read case-insensitively and the body as the call carried
    /// it. Before any call the list is empty, and reading it twice returns the
    /// same records both times.
    // covers: Core\Test::sentHttp
    #[test]
    fn sent_http_returns_one_record_per_call_in_the_order_they_were_made() {
        fn text(of: &str) -> Value {
            Value::text(of)
        }
        fn sent(ctx: &mut Ctx) -> Vec<String> {
            let answered = nvs_runtime::call(nvs_core_test_sent_http::HELPER, ctx, &[APPLICATION])
                .expect("reading the record cannot fail");
            let list = crate::arr::borrowed(answered.array_ptr().expect("a list of records"));
            let mut seen = Vec::new();
            let mut index = 0_i64;
            while let Some(record) = list.get_index(index) {
                let object = record.obj_ptr().expect("a `Core\\Test\\SentRequest`");
                let verb = crate::instance::slot(object, SENT_METHOD_SLOT)
                    .as_int()
                    .expect("the verb is a case ordinal");
                let url = crate::instance::slot(object, SENT_URL_SLOT);
                let body = crate::instance::slot(object, SENT_BODY_SLOT);
                let name = text("Authorization");
                let header =
                    nvs_runtime::call(nvs_core_test_sent_header::HELPER, ctx, &[record, name])
                        .expect("reading a header cannot fail");
                dropped(name);
                seen.push(format!(
                    "{verb} {} {:?} {:?}",
                    url.as_text().expect("the URL is a string"),
                    header.as_text(),
                    body.as_bytes().expect("the body is bytes"),
                ));
                dropped(header);
                index += 1;
            }
            dropped(answered);
            seen
        }

        let mut ctx = Ctx::buffered();
        assert!(sent(&mut ctx).is_empty(), "nothing was sent yet");

        ctx.faked_http_mut().record(nvs_runtime::HttpSent {
            verb: "GET".into(),
            url: "https://shop.example.com/items?page=2".into(),
            headers: vec![("authorization".into(), "Bearer abc".into())],
            body: Vec::new(),
        });
        ctx.faked_http_mut().record(nvs_runtime::HttpSent {
            verb: "POST".into(),
            url: "https://shop.example.com/orders".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: b"{\"sku\":\"mug\"}".to_vec(),
        });
        let get = crate::router::method_case("GET").expect("a verb the roster names");
        let post = crate::router::method_case("POST").expect("a verb the roster names");
        let expected = [
            format!("{get} https://shop.example.com/items?page=2 Some(\"Bearer abc\") []"),
            format!(
                "{post} https://shop.example.com/orders None {:?}",
                b"{\"sku\":\"mug\"}"
            ),
        ];
        assert_eq!(
            sent(&mut ctx),
            expected,
            "each call keeps its fields and its place"
        );
        assert_eq!(
            sent(&mut ctx),
            expected,
            "reading the record does not consume it"
        );
    }

    /// Each `Core\Test\SentRequest` member returns its field with a reference
    /// of the caller's own, so reading twice returns the same value and
    /// releasing a reading leaves the record whole. `header` matches a name in
    /// any case and returns `null` for a header the call did not carry, and a
    /// receiver that is not a record throws from every member.
    // covers: Core\Test\SentRequest::method, Core\Test\SentRequest::url, Core\Test\SentRequest::header, Core\Test\SentRequest::body
    #[test]
    fn sent_request_members_read_their_fields_and_refuse_a_stranger() {
        fn text(of: &str) -> Value {
            Value::text(of)
        }
        fn header(ctx: &mut Ctx, record: Value, name: &str) -> Option<String> {
            let name = text(name);
            let read = nvs_runtime::call(nvs_core_test_sent_header::HELPER, ctx, &[record, name])
                .expect("reading a header cannot fail");
            dropped(name);
            let value = read.as_text().map(str::to_owned);
            dropped(read);
            value
        }
        fn read(ctx: &mut Ctx, record: Value) -> String {
            let verb = nvs_runtime::call(nvs_core_test_sent_method::HELPER, ctx, &[record])
                .expect("reading the method cannot fail");
            let url = nvs_runtime::call(nvs_core_test_sent_url::HELPER, ctx, &[record])
                .expect("reading the URL cannot fail");
            let body = nvs_runtime::call(nvs_core_test_sent_body::HELPER, ctx, &[record])
                .expect("reading the body cannot fail");
            let seen = format!(
                "{} {} {:?} {:?} {:?}",
                verb.as_int().expect("the method is a case ordinal"),
                url.as_text().expect("the URL is a string"),
                header(ctx, record, "CONTENT-TYPE"),
                header(ctx, record, "x-trace"),
                body.as_bytes().expect("the body is bytes"),
            );
            dropped(verb);
            dropped(url);
            dropped(body);
            seen
        }

        let mut ctx = Ctx::buffered();
        ctx.faked_http_mut().record(nvs_runtime::HttpSent {
            verb: "PUT".into(),
            url: "https://shop.example.com/items/7?draft=1".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: b"{\"stock\":3}".to_vec(),
        });
        let answered = nvs_runtime::call(nvs_core_test_sent_http::HELPER, &mut ctx, &[APPLICATION])
            .expect("reading the record cannot fail");
        let record = crate::arr::borrowed(answered.array_ptr().expect("a list of records"))
            .get_index(0)
            .expect("one record");
        let put = crate::router::method_case("PUT").expect("a verb the roster names");
        let expected = format!(
            "{put} https://shop.example.com/items/7?draft=1 Some(\"application/json\") None {:?}",
            b"{\"stock\":3}"
        );
        assert_eq!(read(&mut ctx, record), expected, "the call's own fields");
        assert_eq!(
            read(&mut ctx, record),
            expected,
            "releasing a reading leaves the record whole"
        );
        dropped(answered);

        let stranger = Value::int(7);
        let members: [nvs_runtime::Helper; 3] = [
            nvs_core_test_sent_method::HELPER,
            nvs_core_test_sent_url::HELPER,
            nvs_core_test_sent_body::HELPER,
        ];
        for member in members {
            assert!(
                nvs_runtime::call(member, &mut ctx, &[stranger]).is_err(),
                "a receiver that is not a record throws"
            );
            let _ = ctx.take_pending();
        }
        let name = text("content-type");
        assert!(
            nvs_runtime::call(
                nvs_core_test_sent_header::HELPER,
                &mut ctx,
                &[stranger, name]
            )
            .is_err(),
            "a receiver that is not a record throws from `header` too"
        );
        dropped(name);
        let _ = ctx.take_pending();
    }

    /// A test request gives the child the links of the row its `mount` key
    /// names, resolved by the function `nvs serve` calls. A link from `/blog`
    /// goes through `/shop`, from the same scan. A link from `/admin` meets a
    /// tie that the canonical block breaks. A `mount` no row has gives no table.
    #[test]
    fn a_test_request_gives_the_servers_link_to_another_module() {
        const HANDLER: &str = r"Framework\Shop\View\Index::render";

        /// A unit with a mount table that writes back where its one link goes.
        #[derive(Debug)]
        struct Linked(nvs_runtime::inproc::Mounts, Vec<String>);

        impl nvs_runtime::inproc::Answering for Linked {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                _inbound: Box<nvs_runtime::Inbound>,
                links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                let written = match links {
                    None => "no table".to_owned(),
                    Some(links) => links
                        .get(HANDLER)
                        .map_or_else(|| "unlinked".to_owned(), |link| link.prefix.clone()),
                };
                Ok(nvs_runtime::host::Completion {
                    ok: true,
                    value: nvs_runtime::OwnedValue::null(),
                    output: written.into_bytes().into(),
                    content_type: None,
                    file_body: None,
                    style_nonce: None,
                    http: None,
                    status: None,
                    headers: Vec::new(),
                    error: None,
                    wall: None,
                    trace: Vec::new(),
                    coverage: None,
                    trace_sink: None,
                    store: None,
                    recorded: None,
                }
                .into())
            }

            fn mounts(&self) -> Option<&nvs_runtime::inproc::Mounts> {
                Some(&self.0)
            }

            fn module_links(&self) -> &[String] {
                &self.1
            }
        }

        fn row(
            prefix: &str,
            entry: &str,
            block: usize,
            canonical: bool,
        ) -> nvs_config::mount::Mounted {
            nvs_config::mount::Mounted {
                prefix: prefix.to_owned(),
                host: None,
                entry: entry.into(),
                root: "/www".into(),
                origin: None,
                captures: Vec::new(),
                block,
                canonical,
                name: None,
                links: None,
            }
        }

        fn asked(ctx: &mut Ctx, mount: &str) -> String {
            let args = request_args("GET", "/", mount, nvs_runtime::NvsArray::new());
            let answered = nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args)
                .expect("an installed unit answers");
            for arg in args {
                dropped(arg);
            }
            let object = answered.obj_ptr().expect("a `Core\\Test\\Response`");
            let body = crate::instance::slot(object, BODY_SLOT);
            let body = std::str::from_utf8(body.as_bytes().expect("the body is a `bytes`"))
                .expect("the answer is UTF-8")
                .to_owned();
            dropped(answered);
            body
        }

        // Two modules of one scan, a second mount of the shop, and an admin module.
        let rows = vec![
            row("/blog", "/www/Blog/public/index.nvs", 0, false),
            row("/shop", "/www/Shop/public/index.nvs", 0, false),
            row("/old-shop", "/www/Shop/public/index.nvs", 1, true),
            row("/admin", "/www/Admin/public/index.nvs", 2, false),
        ];
        let shop = std::collections::HashSet::from([HANDLER.to_owned()]);
        let serves = vec![Default::default(), shop.clone(), shop, Default::default()];
        let server = |from: usize| {
            let serving = |at: usize, handler: &str| {
                serves
                    .get(at)
                    .is_some_and(|set: &std::collections::HashSet<String>| set.contains(handler))
            };
            nvs_config::mount::link(&rows, &serving, from, HANDLER)
                .expect("the server links this row")
                .prefix
        };
        let (from_blog, from_admin) = (server(0), server(3));
        let unit = Linked(
            nvs_runtime::inproc::Mounts { rows, serves },
            vec![HANDLER.to_owned()],
        );

        let mut ctx = Ctx::buffered();
        let answers = nvs_runtime::inproc::scoped(&unit, || {
            [
                asked(&mut ctx, "/blog"),
                asked(&mut ctx, "/admin"),
                asked(&mut ctx, "/nowhere"),
            ]
        });
        assert_eq!(
            answers,
            [
                "/shop".to_owned(),
                "/old-shop".to_owned(),
                "no table".to_owned()
            ],
            "a test request did not get the row the server picks"
        );
        assert_eq!(
            [from_blog, from_admin],
            ["/shop".to_owned(), "/old-shop".to_owned()],
            "the server picked another row than the test request got"
        );
    }

    /// `request` hands the unit under test one request built from its
    /// arguments, and returns a `Core\Test\Response` carrying the status and
    /// the bytes the unit wrote. A unit that declares no status gives `200`.
    /// The mount's captures reach the request in order. Captures without a
    /// mount, captures that are not a list, no unit under test and a request
    /// from inside a request each throw and say why.
    // covers: Core\Test::request
    #[test]
    fn request_returns_the_units_status_and_bytes_and_throws_with_no_unit() {
        /// A unit that writes back the request it was handed, and declares the
        /// status it was built with.
        #[derive(Debug)]
        struct Echo(Option<u16>);

        impl nvs_runtime::inproc::Answering for Echo {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                inbound: Box<nvs_runtime::Inbound>,
                _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                let written = format!(
                    "{} {} query={} mount={} captures={} headers={}",
                    inbound.method(),
                    inbound.path(),
                    inbound.query(),
                    inbound.mount_prefix(),
                    inbound.mount_captures().join(","),
                    inbound.headers().len(),
                );
                Ok(nvs_runtime::host::Completion {
                    ok: true,
                    value: nvs_runtime::OwnedValue::null(),
                    output: written.into_bytes().into(),
                    content_type: None,
                    file_body: None,
                    style_nonce: None,
                    http: None,
                    status: self.0,
                    headers: Vec::new(),
                    error: None,
                    wall: None,
                    trace: Vec::new(),
                    coverage: None,
                    trace_sink: None,
                    store: None,
                    recorded: None,
                }
                .into())
            }
        }

        fn asked(
            ctx: &mut Ctx,
            verb: &str,
            target: &str,
            mount: &str,
            captures: &[&str],
        ) -> Result<Value, i32> {
            let mut listed = nvs_runtime::NvsArray::new();
            for capture in captures {
                listed.append(Value::text(capture));
            }
            let args = request_args(verb, target, mount, listed);
            let answered = nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args);
            for arg in args {
                dropped(arg);
            }
            answered
        }
        fn read(answered: Value) -> (i64, String) {
            let object = answered.obj_ptr().expect("a `Core\\Test\\Response`");
            let status = crate::instance::slot(object, STATUS_SLOT)
                .as_int()
                .expect("the status is an integer");
            let body = crate::instance::slot(object, BODY_SLOT);
            let body = std::str::from_utf8(body.as_bytes().expect("the body is a `bytes`"))
                .expect("the echo is UTF-8")
                .to_owned();
            dropped(answered);
            (status, body)
        }

        let mut ctx = Ctx::buffered();
        let silent = nvs_runtime::inproc::scoped(&Echo(None), || {
            asked(
                &mut ctx,
                "GET",
                "/users/7?tab=2",
                "/shop/acme/eu",
                &["acme", "eu"],
            )
        })
        .expect("an installed unit answers");
        assert_eq!(
            read(silent),
            (
                200,
                "GET /users/7 query=tab=2 mount=/shop/acme/eu captures=acme,eu headers=0"
                    .to_owned()
            ),
            "the target splits at `?`, the mount and its captures cross in order, and no \
             status reads as `200`"
        );
        let declared = nvs_runtime::inproc::scoped(&Echo(Some(201)), || {
            asked(&mut ctx, "POST", "/orders", "", &[])
        })
        .expect("an installed unit answers");
        assert_eq!(
            read(declared),
            (
                201,
                "POST /orders query= mount= captures= headers=0".to_owned()
            ),
            "the status the unit declared is the one returned"
        );

        let rootless =
            nvs_runtime::inproc::scoped(&Echo(None), || asked(&mut ctx, "GET", "/", "", &["acme"]));
        assert!(rootless.is_err(), "captures without a mount throw");
        let message = ctx.take_pending().unwrap_or_default();
        assert!(
            message.contains("`captures` needs a `mount`"),
            "the error names the missing mount: {message}"
        );

        let mut keyed = nvs_runtime::NvsArray::new();
        keyed.set(nvs_runtime::NvsStr::new(b"tenant"), Value::text("acme"));
        let keyed = Value::array(keyed);
        let refused = captures_of(&keyed).expect_err("a map is not a list of captures");
        dropped(keyed);
        assert!(
            format!("{refused:?}").contains("must be a list"),
            "the error says what the option is: {refused:?}"
        );

        assert!(
            asked(&mut ctx, "GET", "/", "", &[]).is_err(),
            "a run with no unit under test throws"
        );
        let message = ctx.take_pending().unwrap_or_default();
        assert!(
            message.starts_with("Core\\Test::request could not run the request: there is no unit"),
            "the error names the missing unit: {message}"
        );

        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/served", ""));
        let inside =
            nvs_runtime::inproc::scoped(&Echo(None), || asked(&mut ctx, "GET", "/again", "", &[]));
        assert!(inside.is_err(), "a request made inside a request throws");
        let message = ctx.take_pending().unwrap_or_default();
        assert!(
            message.contains("may not be made from inside one"),
            "the error names the re-entry: {message}"
        );
    }

    /// `status` and `body` each return their slot with a reference of the
    /// caller's own, so reading twice returns the same value and releasing a
    /// reading leaves the response whole. A request whose unit failed answers
    /// `500` and an empty body, whatever it declared and wrote, and a receiver
    /// that is not a response throws.
    // covers: Core\Test\Response::status, Core\Test\Response::body
    #[test]
    fn response_members_read_their_slots_and_a_failed_unit_answers_500_and_nothing() {
        /// A unit that declares `201`, writes a half page, and then reports
        /// whether it failed.
        #[derive(Debug)]
        struct HalfPage(bool);

        impl nvs_runtime::inproc::Answering for HalfPage {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                _inbound: Box<nvs_runtime::Inbound>,
                _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                Ok(nvs_runtime::host::Completion {
                    ok: !self.0,
                    value: nvs_runtime::OwnedValue::null(),
                    output: b"half a page".to_vec().into(),
                    content_type: None,
                    file_body: None,
                    style_nonce: None,
                    http: None,
                    status: Some(201),
                    headers: Vec::new(),
                    error: None,
                    wall: None,
                    trace: Vec::new(),
                    coverage: None,
                    trace_sink: None,
                    store: None,
                    recorded: None,
                }
                .into())
            }
        }

        fn asked(ctx: &mut Ctx, unit: &HalfPage) -> Value {
            let args = request_args("GET", "/page", "", nvs_runtime::NvsArray::new());
            let answered = nvs_runtime::inproc::scoped(unit, || {
                nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args)
            })
            .expect("an installed unit answers");
            for arg in args {
                dropped(arg);
            }
            answered
        }
        fn read(ctx: &mut Ctx, response: Value) -> (i64, String) {
            let status = nvs_runtime::call(nvs_core_test_response_status::HELPER, ctx, &[response])
                .expect("reading the status cannot fail");
            let body = nvs_runtime::call(nvs_core_test_response_body::HELPER, ctx, &[response])
                .expect("reading the body cannot fail");
            let read = (
                status.as_int().expect("the status is an integer"),
                body.as_text().expect("the body is a string").to_owned(),
            );
            dropped(status);
            dropped(body);
            read
        }

        let mut ctx = Ctx::buffered();
        let answered = asked(&mut ctx, &HalfPage(false));
        let expected = (201, "half a page".to_owned());
        assert_eq!(read(&mut ctx, answered), expected, "the unit's own answer");
        assert_eq!(
            read(&mut ctx, answered),
            expected,
            "releasing a reading leaves the response whole"
        );
        dropped(answered);

        let failed = asked(&mut ctx, &HalfPage(true));
        assert_eq!(
            read(&mut ctx, failed),
            (500, String::new()),
            "a failed unit answers what the server sends"
        );
        dropped(failed);

        let stranger = Value::int(7);
        assert!(
            nvs_runtime::call(nvs_core_test_response_body::HELPER, &mut ctx, &[stranger]).is_err(),
            "a receiver that is not a response throws"
        );
        let _ = ctx.take_pending();
    }

    /// `error` names the error that ended a failed request as `Class: message`,
    /// and is `null` for a request that did not fail and for a failure that
    /// carried no error.
    // covers: Core\Test\Response::error
    #[test]
    fn response_error_names_what_ended_a_failed_request_and_is_null_otherwise() {
        /// A unit that ends with `error`, failing exactly when `failed` is set.
        #[derive(Debug)]
        struct Ends {
            failed: bool,
            error: Option<nvs_runtime::host::Failure>,
        }

        impl nvs_runtime::inproc::Answering for Ends {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                _inbound: Box<nvs_runtime::Inbound>,
                _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                Ok(nvs_runtime::host::Completion {
                    ok: !self.failed,
                    value: nvs_runtime::OwnedValue::null(),
                    output: b"a page".to_vec().into(),
                    content_type: None,
                    file_body: None,
                    style_nonce: None,
                    http: None,
                    status: None,
                    headers: Vec::new(),
                    error: self.error.clone(),
                    wall: None,
                    trace: Vec::new(),
                    coverage: None,
                    trace_sink: None,
                    store: None,
                    recorded: None,
                }
                .into())
            }
        }

        fn error_of(ctx: &mut Ctx, unit: &Ends) -> Option<String> {
            let args = request_args("GET", "/cart", "", nvs_runtime::NvsArray::new());
            let answered = nvs_runtime::inproc::scoped(unit, || {
                nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args)
            })
            .expect("an installed unit answers");
            for arg in args {
                dropped(arg);
            }
            let error = nvs_runtime::call(nvs_core_test_response_error::HELPER, ctx, &[answered])
                .expect("reading the error cannot fail");
            let read = (!matches!(error.tag(), Some(Tag::Null)))
                .then(|| error.as_text().expect("the error is a string").to_owned());
            dropped(error);
            dropped(answered);
            read
        }

        let mut ctx = Ctx::buffered();
        let thrown = nvs_runtime::host::Failure {
            class: "RuntimeError".to_owned(),
            message: "the cart is empty".to_owned(),
            limit: None,
            location: String::new(),
            stack: None,
            retry: None,
        };
        assert_eq!(
            error_of(
                &mut ctx,
                &Ends {
                    failed: true,
                    error: Some(thrown)
                }
            ),
            Some("RuntimeError: the cart is empty".to_owned()),
            "a failed request names its error as `Class: message`"
        );
        assert_eq!(
            error_of(
                &mut ctx,
                &Ends {
                    failed: false,
                    error: None
                }
            ),
            None,
            "a request that did not fail has no error"
        );
        assert_eq!(
            error_of(
                &mut ctx,
                &Ends {
                    failed: true,
                    error: None
                }
            ),
            None,
            "a failure that carried no error is `null`"
        );

        let stranger = Value::int(7);
        assert!(
            nvs_runtime::call(nvs_core_test_response_error::HELPER, &mut ctx, &[stranger]).is_err(),
            "a receiver that is not a response throws"
        );
        let _ = ctx.take_pending();
    }

    /// A route that answers with octets that are not UTF-8 — a PDF, an image —
    /// still returns a response: its status and its `bytes` read, and only
    /// `body`, `json` and `jsonAs` throw, each with one `RuntimeError` text.
    // covers: Core\Test::request, Core\Test\Response::body, Core\Test\Response::json, Core\Test\Response::bytes
    #[test]
    fn a_body_that_is_not_utf8_reads_its_status_and_only_its_text_readers_throw() {
        /// A unit that answers `201` with a body that starts like a PDF and is
        /// not UTF-8.
        #[derive(Debug)]
        struct Octets;

        impl nvs_runtime::inproc::Answering for Octets {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                _inbound: Box<nvs_runtime::Inbound>,
                _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                Ok(nvs_runtime::host::Completion {
                    ok: true,
                    value: nvs_runtime::OwnedValue::null(),
                    output: b"%PDF-1.7\n\xff\xfe".to_vec().into(),
                    content_type: Some("application/pdf".into()),
                    file_body: None,
                    style_nonce: None,
                    http: None,
                    status: Some(201),
                    headers: Vec::new(),
                    error: None,
                    wall: None,
                    trace: Vec::new(),
                    coverage: None,
                    trace_sink: None,
                    store: None,
                    recorded: None,
                }
                .into())
            }
        }

        let mut ctx = Ctx::buffered();
        let args = request_args("GET", "/document.pdf", "", nvs_runtime::NvsArray::new());
        let answered = nvs_runtime::inproc::scoped(&Octets, || {
            nvs_runtime::call(nvs_core_test_request::HELPER, &mut ctx, &args)
        })
        .expect("a body that is not UTF-8 is still a response");
        for arg in args {
            dropped(arg);
        }

        let status =
            nvs_runtime::call(nvs_core_test_response_status::HELPER, &mut ctx, &[answered])
                .expect("reading the status cannot fail");
        assert_eq!(status.as_int(), Some(201), "the status the unit declared");
        dropped(status);

        let octets = nvs_runtime::call(nvs_core_test_response_bytes::HELPER, &mut ctx, &[answered])
            .expect("reading the bytes cannot fail");
        assert_eq!(
            octets.as_bytes(),
            Some(&b"%PDF-1.7\n\xff\xfe"[..]),
            "`bytes` returns every octet the unit wrote"
        );
        dropped(octets);
        let again = nvs_runtime::call(nvs_core_test_response_bytes::HELPER, &mut ctx, &[answered])
            .expect("reading the bytes twice cannot fail");
        assert_eq!(
            again.as_bytes(),
            Some(&b"%PDF-1.7\n\xff\xfe"[..]),
            "releasing a reading leaves the response whole"
        );
        dropped(again);

        assert!(
            nvs_runtime::call(nvs_core_test_response_body::HELPER, &mut ctx, &[answered]).is_err(),
            "`body` throws for octets that are not UTF-8"
        );
        let from_body = ctx.take_pending().unwrap_or_default();
        assert!(
            from_body.contains("not valid UTF-8"),
            "the error says why: {from_body}"
        );
        let no_depth = Value::uint(512);
        assert!(
            nvs_runtime::call(
                nvs_core_test_response_json::HELPER,
                &mut ctx,
                &[answered, no_depth]
            )
            .is_err(),
            "`json` throws for octets that are not UTF-8"
        );
        let from_json = ctx.take_pending().unwrap_or_default();
        assert_eq!(
            from_json.replace("::json", "::body"),
            from_body,
            "both readers throw the same error, each naming itself"
        );
        dropped(answered);
    }

    /// `body` keeps the `string` it checked, so a second call returns the
    /// same allocation and allocates nothing, and a body that is not UTF-8
    /// throws the same error on every call.
    // covers: Core\Test\Response::body
    #[test]
    fn body_keeps_the_string_it_checked_and_a_second_call_allocates_nothing() {
        fn response(octets: &[u8]) -> Value {
            crate::instance::build(
                &RESPONSE,
                [
                    Value::int(200),
                    Value::bytes(nvs_runtime::NvsStr::new(octets)),
                    Value::array(nvs_runtime::NvsArray::new()),
                    Value::null(),
                    Value::null(),
                ],
            )
        }

        let mut ctx = Ctx::buffered();
        let answered = response(b"hello");
        let first = nvs_runtime::call(nvs_core_test_response_body::HELPER, &mut ctx, &[answered])
            .expect("a UTF-8 body reads");
        let before = nvs_runtime::budget::allocations();
        let second = nvs_runtime::call(nvs_core_test_response_body::HELPER, &mut ctx, &[answered])
            .expect("a UTF-8 body reads twice");
        assert_eq!(
            nvs_runtime::budget::allocations() - before,
            0,
            "the second `body` call allocated"
        );
        assert_eq!(second.as_text(), Some("hello"));
        assert_eq!(
            first.buffer_ptr(),
            second.buffer_ptr(),
            "both calls return the one kept string"
        );
        dropped(first);
        dropped(second);
        dropped(answered);

        let broken = response(b"\xff");
        let mut errors = Vec::new();
        for _ in 0..2 {
            assert!(
                nvs_runtime::call(nvs_core_test_response_body::HELPER, &mut ctx, &[broken])
                    .is_err(),
                "`body` throws for octets that are not UTF-8"
            );
            errors.push(ctx.take_pending().unwrap_or_default());
        }
        assert!(errors[0].contains("not valid UTF-8"), "{}", errors[0]);
        assert_eq!(errors[0], errors[1], "every call throws the same error");
        dropped(broken);
    }

    /// A unit that answers `body` under `content_type` with `rows` declared, or
    /// fails after declaring them.
    #[derive(Debug)]
    struct Declares {
        content_type: Option<&'static str>,
        rows: Vec<nvs_runtime::DeclaredHeader>,
        body: &'static [u8],
        fails: bool,
    }

    impl nvs_runtime::inproc::Answering for Declares {
        fn answer(
            &self,
            _ctx: &mut Ctx,
            _inbound: Box<nvs_runtime::Inbound>,
            _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
        ) -> Result<nvs_runtime::inproc::Answered, String> {
            Ok(nvs_runtime::host::Completion {
                ok: !self.fails,
                value: nvs_runtime::OwnedValue::null(),
                output: self.body.to_vec().into(),
                content_type: self.content_type.map(Into::into),
                file_body: None,
                style_nonce: None,
                http: None,
                status: None,
                headers: self.rows.clone(),
                error: None,
                wall: None,
                trace: Vec::new(),
                coverage: None,
                trace_sink: None,
                store: None,
                recorded: None,
            }
            .into())
        }
    }

    /// `Core\Test::request` against `unit`, with every option at its default.
    fn declared(ctx: &mut Ctx, unit: &Declares) -> Value {
        let args = request_args("GET", "/page", "", nvs_runtime::NvsArray::new());
        let answered = nvs_runtime::inproc::scoped(unit, || {
            nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args)
        })
        .expect("an installed unit answers");
        for arg in args {
            dropped(arg);
        }
        answered
    }

    /// A unit whose program called `Core\Response::sendFile`: it names the
    /// file and writes no byte, as the member does on a request.
    #[derive(Debug)]
    struct SendsFile(std::path::PathBuf);

    impl nvs_runtime::inproc::Answering for SendsFile {
        fn answer(
            &self,
            _ctx: &mut Ctx,
            _inbound: Box<nvs_runtime::Inbound>,
            _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
        ) -> Result<nvs_runtime::inproc::Answered, String> {
            Ok(nvs_runtime::host::Completion {
                ok: true,
                value: nvs_runtime::OwnedValue::null(),
                output: Vec::<u8>::new().into(),
                content_type: None,
                file_body: Some(Box::new(nvs_runtime::host::FileBody::new(&self.0, &self.0))),
                style_nonce: None,
                http: None,
                status: None,
                headers: Vec::new(),
                error: None,
                wall: None,
                trace: Vec::new(),
                coverage: None,
                trace_sink: None,
                store: None,
                recorded: None,
            }
            .into())
        }
    }

    /// A response that names a file answers with the file's bytes, typed by
    /// the static policy's table, as the server sends it. A file that is gone
    /// by the time the response is read throws and names it.
    // covers: Core\Test::request
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_response_that_sends_a_file_answers_with_its_bytes_and_its_media_type() {
        let dir = nvs_repo::scratch("test-request-send-file");
        let script = dir.join("app.js");
        std::fs::write(&script, b"console.log(1)\n").expect("the scratch file is written");
        let mut ctx = Ctx::buffered();
        let args = request_args("GET", "/app.js", "", nvs_runtime::NvsArray::new());
        let answered = nvs_runtime::inproc::scoped(&SendsFile(script.clone()), || {
            nvs_runtime::call(nvs_core_test_request::HELPER, &mut ctx, &args)
        })
        .expect("an installed unit answers");
        let object = answered.obj_ptr().expect("a `Core\\Test\\Response`");
        assert_eq!(
            crate::instance::slot(object, BODY_SLOT).as_bytes(),
            Some(&b"console.log(1)\n"[..]),
            "the body is the file's bytes"
        );
        let name = Value::text("content-type");
        let typed = nvs_runtime::call(
            nvs_core_test_response_header::HELPER,
            &mut ctx,
            &[answered, name],
        )
        .expect("reading a header cannot fail");
        assert_eq!(
            typed.as_text(),
            Some("text/javascript; charset=utf-8"),
            "the type is the static policy's for `.js`"
        );
        dropped(typed);
        dropped(answered);

        let gone = nvs_runtime::inproc::scoped(&SendsFile(dir.join("gone.js")), || {
            nvs_runtime::call(nvs_core_test_request::HELPER, &mut ctx, &args)
        });
        assert!(gone.is_err(), "a file that is gone throws");
        let message = ctx.take_pending().unwrap_or_default();
        assert!(
            message.contains("could not read the file the response sent"),
            "the error says what it could not read: {message}"
        );
        dropped(name);
        for arg in args {
            dropped(arg);
        }
    }

    /// `Core\Json::encode` of `value`, so an array answer compares as one
    /// string. Releases `value`.
    fn encoded(ctx: &mut Ctx, value: Value) -> String {
        let written = nvs_runtime::call(
            crate::json::nvs_core_json_encode::HELPER,
            ctx,
            &[value, Value::bool(false), Value::bool(false)],
        )
        .expect("an answer of arrays and strings encodes");
        let text = written
            .as_text()
            .expect("the encoding is a string")
            .to_owned();
        dropped(written);
        dropped(value);
        text
    }

    /// `headers` is the server's composition: `Content-Type` first, the
    /// declared type or HTML where none was declared, then every declared row —
    /// a replacing row takes the place of every line under its name, an
    /// appending row joins them. `header` matches any case, joins repeated
    /// lines with `, `, answers `null` for a field the answer did not carry,
    /// and refuses `Set-Cookie`, which `cookies` reads by name. A failed unit
    /// answers no headers at all.
    // covers: Core\Test\Response::header, Core\Test\Response::headers, Core\Test\Response::cookies
    #[test]
    fn response_headers_are_what_the_server_sends_and_cookies_are_read_by_name() {
        use nvs_runtime::DeclaredHeader;

        let unit = Declares {
            content_type: None,
            rows: vec![
                DeclaredHeader::set("Content-Type", "application/json"),
                DeclaredHeader::set("Allow", "GET, POST"),
                DeclaredHeader::add("Set-Cookie", "sid=abc; Path=/; HttpOnly"),
                DeclaredHeader::add("set-cookie", " theme = dark ;Secure"),
                DeclaredHeader::add("Set-Cookie", "no-equals-sign"),
                DeclaredHeader::add("Set-Cookie", "sid=xyz"),
                DeclaredHeader::add("Vary", "Accept"),
                DeclaredHeader::add("vary", "Cookie"),
            ],
            body: b"{}",
            fails: false,
        };
        let mut ctx = Ctx::buffered();
        let response = declared(&mut ctx, &unit);

        let all = nvs_runtime::call(
            nvs_core_test_response_headers::HELPER,
            &mut ctx,
            &[response],
        )
        .expect("reading the headers cannot fail");
        assert_eq!(
            encoded(&mut ctx, all),
            r#"{"content-type":["application/json"],"allow":["GET, POST"],"set-cookie":["sid=abc; Path=/; HttpOnly"," theme = dark ;Secure","no-equals-sign","sid=xyz"],"vary":["Accept","Cookie"]}"#,
            "the declared type replaces HTML, and each row lands as the server applies it"
        );

        fn header(ctx: &mut Ctx, response: Value, name: &str) -> Result<Option<String>, String> {
            let name = Value::text(name);
            let read = nvs_runtime::call(
                nvs_core_test_response_header::HELPER,
                ctx,
                &[response, name],
            );
            dropped(name);
            match read {
                Ok(value) => {
                    let seen = value.as_text().map(str::to_owned);
                    dropped(value);
                    Ok(seen)
                }
                Err(_) => Err(ctx.take_pending().unwrap_or_default().into_owned()),
            }
        }
        assert_eq!(
            header(&mut ctx, response, "ALLOW"),
            Ok(Some("GET, POST".to_owned())),
            "any case"
        );
        assert_eq!(
            header(&mut ctx, response, "vary"),
            Ok(Some("Accept, Cookie".to_owned())),
            "two lines joined in order"
        );
        assert_eq!(
            header(&mut ctx, response, "location"),
            Ok(None),
            "a field it did not carry"
        );
        let refused =
            header(&mut ctx, response, "Set-Cookie").expect_err("`Set-Cookie` does not join");
        assert!(
            refused.contains("cookies()"),
            "the refusal names the reader that reads it: {refused}"
        );

        let cookies = nvs_runtime::call(
            nvs_core_test_response_cookies::HELPER,
            &mut ctx,
            &[response],
        )
        .expect("reading the cookies cannot fail");
        assert_eq!(
            encoded(&mut ctx, cookies),
            r#"{"sid":"xyz","theme":"dark"}"#,
            "trimmed, attributes dropped, a line with no `=` skipped, the last value kept"
        );
        dropped(response);

        let plain = declared(
            &mut ctx,
            &Declares {
                content_type: Some("text/plain"),
                rows: Vec::new(),
                body: b"",
                fails: false,
            },
        );
        let all = nvs_runtime::call(nvs_core_test_response_headers::HELPER, &mut ctx, &[plain])
            .expect("reading the headers cannot fail");
        assert_eq!(
            encoded(&mut ctx, all),
            r#"{"content-type":["text/plain"]}"#,
            "the declared media type with no rows"
        );
        dropped(plain);

        let echoed = declared(
            &mut ctx,
            &Declares {
                content_type: None,
                rows: Vec::new(),
                body: b"",
                fails: false,
            },
        );
        let all = nvs_runtime::call(nvs_core_test_response_headers::HELPER, &mut ctx, &[echoed])
            .expect("reading the headers cannot fail");
        assert_eq!(
            encoded(&mut ctx, all),
            format!(
                r#"{{"content-type":["{}"]}}"#,
                nvs_runtime::host::ECHOED_MEDIA_TYPE
            ),
            "an answer that only echoed is HTML, as the server sends it"
        );
        dropped(echoed);

        let failed = declared(
            &mut ctx,
            &Declares {
                content_type: Some("application/json"),
                rows: vec![DeclaredHeader::set("Allow", "GET")],
                body: b"{}",
                fails: true,
            },
        );
        let all = nvs_runtime::call(nvs_core_test_response_headers::HELPER, &mut ctx, &[failed])
            .expect("reading the headers cannot fail");
        assert_eq!(
            encoded(&mut ctx, all),
            "[]",
            "a failed unit answers no headers"
        );
        let cookies =
            nvs_runtime::call(nvs_core_test_response_cookies::HELPER, &mut ctx, &[failed])
                .expect("reading the cookies cannot fail");
        assert_eq!(encoded(&mut ctx, cookies), "[]", "and no cookies");
        dropped(failed);
    }

    /// `json` decodes the body at the depth it is given and decodes it again on
    /// every call; `jsonAs` hydrates it into the class it is handed. Both
    /// refuse a depth outside `1..=1024` before the body is read, and an empty
    /// body, which is not the document `null`.
    // covers: Core\Test\Response::json, Core\Test\Response::jsonAs
    #[test]
    fn response_json_readers_decode_the_body_and_refuse_a_bad_depth_and_no_body() {
        use nvs_runtime::{ClassTable, CodecField, CodecTy};

        let mut table = ClassTable::new();
        // `$` cannot start a Novis identifier, so no declared class collides.
        let id = table.define("$shape{name}".to_owned(), &["name"], &[]);
        let codec = vec![CodecField {
            key: "name".to_owned(),
            slot: 0,
            param: Some(0),
            ty: CodecTy::Str,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        }];
        let shape = table.define_shape_codec(codec, vec![std::ptr::null()], vec![std::ptr::null()]);
        // The table lives until the test returns, after every instance made
        // from it is released.
        let class = table.desc(id);

        let json = |ctx: &mut Ctx, response: Value, depth: u64| {
            nvs_runtime::call(
                nvs_core_test_response_json::HELPER,
                ctx,
                &[response, Value::uint(depth)],
            )
        };
        #[expect(unsafe_code, reason = "the table lives until the test returns")]
        let (written, codec) = unsafe { (Value::class_desc(class), Value::shape_codec(shape)) };
        let json_as = |ctx: &mut Ctx, response: Value, depth: u64| {
            nvs_runtime::call(
                nvs_core_test_response_json_as::HELPER,
                ctx,
                &[
                    written,
                    Value::bool(false),
                    codec,
                    response,
                    Value::uint(depth),
                ],
            )
        };

        let mut ctx = Ctx::buffered();
        let unit = Declares {
            content_type: Some("application/json"),
            rows: Vec::new(),
            body: "{\"name\":\"Grüße\"}".as_bytes(),
            fails: false,
        };
        let response = declared(&mut ctx, &unit);
        let first = json(&mut ctx, response, 512).expect("the body is a document");
        let second = json(&mut ctx, response, 2).expect("an object fits a depth of 2");
        assert_eq!(encoded(&mut ctx, first), r#"{"name":"Grüße"}"#, "decoded");
        assert_eq!(
            encoded(&mut ctx, second),
            r#"{"name":"Grüße"}"#,
            "a second read decodes the same body again"
        );
        assert!(
            json(&mut ctx, response, 1).is_err(),
            "an object does not fit a depth of 1"
        );
        let _ = ctx.take_pending();

        let hydrated = json_as(&mut ctx, response, 512).expect("the body is the object");
        #[expect(
            unsafe_code,
            reason = "the value is an instance this frame holds a reference to, so the \
                      field borrowed from it cannot outlive the allocation"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe {
            nvs_runtime::NvsObj::from_raw(hydrated.obj_ptr().expect("an instance"))
        });
        assert_eq!(
            object.field(0).as_text(),
            Some("Grüße"),
            "the field, decoded"
        );
        dropped(hydrated);

        for (member, read) in [
            ("json", &json as &dyn Fn(&mut Ctx, Value, u64) -> _),
            ("jsonAs", &json_as),
        ] {
            assert!(
                read(&mut ctx, response, 0).is_err(),
                "{member}: a depth of 0"
            );
            let message = ctx.take_pending().unwrap_or_default();
            assert!(
                message.contains("maximumDepth"),
                "{member} names the option: {message}"
            );
        }
        dropped(response);

        let empty = declared(
            &mut ctx,
            &Declares {
                content_type: None,
                rows: Vec::new(),
                body: b"",
                fails: false,
            },
        );
        // `take_pending` answers an empty sentence for a `ParseError` thrown with
        // an issue list under a bare `Ctx`, so the sentence is pinned from Novis
        // by the `.nvst` case that covers these members.
        assert!(json(&mut ctx, empty, 512).is_err(), "no body is not `null`");
        let _ = ctx.take_pending();
        assert!(json_as(&mut ctx, empty, 512).is_err(), "nor an object");
        let _ = ctx.take_pending();
        dropped(empty);
    }

    /// `html` gives the tree `Core\Html::parse` gives, repairs included, and
    /// throws for a body that is empty or not UTF-8, as `json` does.
    // covers: Core\Test\Response::html
    #[test]
    fn node_lookup_response_html_parses_the_body_and_throws_like_json() {
        let mut ctx = Ctx::buffered();
        let answering = |body| Declares {
            content_type: None,
            rows: Vec::new(),
            body,
            fails: false,
        };
        let html = |ctx: &mut Ctx, response: Value| {
            nvs_runtime::call(nvs_core_test_response_html::HELPER, ctx, &[response])
        };

        let written = "<H1 data-testid=title>Grüße<b>!</H1><p>text";
        let response = declared(&mut ctx, &answering(written.as_bytes()));
        let page = html(&mut ctx, response).expect("HTML always parses");
        let text = Value::text(written);
        let parsed = nvs_runtime::call(crate::html::nvs_core_html_parse::HELPER, &mut ctx, &[text])
            .expect("HTML always parses");
        let source = |ctx: &mut Ctx, node: Value| {
            let written =
                nvs_runtime::call(crate::xml::nvs_core_xml_node_source::HELPER, ctx, &[node])
                    .expect("this tree has an XML form");
            let read = written.as_text().expect("source is text").to_owned();
            dropped(written);
            read
        };
        let from_response = source(&mut ctx, page);
        assert_eq!(from_response, source(&mut ctx, parsed));
        assert!(
            from_response.contains("<h1 data-testid=\"title\">Grüße<b>!</b></h1>"),
            "the parser repaired the page: {from_response}"
        );
        for value in [parsed, text, page, response] {
            dropped(value);
        }

        for (body, says) in [(&b""[..], None), (&b"\xff<p>"[..], Some("not valid UTF-8"))] {
            let response = declared(&mut ctx, &answering(body));
            assert!(html(&mut ctx, response).is_err(), "{body:?}");
            // A `ParseError` with an issue list leaves no sentence under a bare
            // `Ctx`, so only the second one is read here.
            let message = ctx.take_pending().unwrap_or_default();
            if let Some(says) = says {
                assert!(message.contains(says), "{body:?} says: {message}");
            }
            dropped(response);
        }
    }

    /// `serverUrl` returns the address the runner armed on this context, and
    /// `null` on a context nobody armed one on.
    // covers: Core\Test::serverUrl
    #[test]
    fn server_url_returns_the_armed_address_and_null_without_one() {
        let mut ctx = Ctx::buffered();
        let unarmed =
            nvs_runtime::call(nvs_core_test_server_url::HELPER, &mut ctx, &[] as &[Value])
                .expect("reading the address cannot fail");
        assert!(
            matches!(unarmed.tag(), Some(Tag::Null)),
            "a context nobody armed has no address"
        );

        ctx.set_test_server("http://127.0.0.1:49152".to_owned());
        let armed = nvs_runtime::call(nvs_core_test_server_url::HELPER, &mut ctx, &[] as &[Value])
            .expect("reading the address cannot fail");
        assert_eq!(
            armed.as_text(),
            Some("http://127.0.0.1:49152"),
            "the address is the one the runner armed, unchanged"
        );
        dropped(armed);
    }

    /// `assertCalled` and `assertNeverCalled` read one record and agree on it.
    /// After two calls to `send` and none to `purge`, `times` holds at the
    /// exact count and fails one either side of it, `with` finds the one call
    /// it names among two, and the pair gives opposite answers for each method.
    // covers: Core\Test::assertCalled, Core\Test::assertNeverCalled
    #[test]
    fn assert_called_and_assert_never_called_agree_over_one_record() {
        fn text(of: &str) -> Value {
            Value::text(of)
        }
        fn outcome(ctx: &mut Ctx, answered: Result<Value, i32>) -> Result<(), String> {
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }
        fn called(
            ctx: &mut Ctx,
            double: Value,
            method: &str,
            times: Option<u64>,
            with: Option<&str>,
        ) -> Result<(), String> {
            let with = with.map_or_else(Value::null, |argument| {
                let mut list = nvs_runtime::NvsArray::new();
                list.append(text(argument));
                Value::array(list)
            });
            let args = [
                double,
                text(method),
                times.map_or_else(Value::null, Value::uint),
                with,
                Value::null(),
            ];
            let answered = nvs_runtime::call(nvs_core_test_assert_called::HELPER, ctx, &args);
            for arg in &args[1..] {
                dropped(*arg);
            }
            outcome(ctx, answered)
        }
        fn never_called(ctx: &mut Ctx, double: Value, method: &str) -> Result<(), String> {
            let args = [double, text(method), Value::null()];
            let answered = nvs_runtime::call(nvs_core_test_assert_never_called::HELPER, ctx, &args);
            dropped(args[1]);
            outcome(ctx, answered)
        }

        let mut interface = nvs_runtime::ClassTable::new();
        let id = interface.define("Mailer", &[] as &[&str], &[]);
        let class = descriptor_for(
            "double",
            interface.desc(id),
            None,
            &[Answer {
                name: "send".to_owned(),
                arity: 1,
                params: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                delegated: None,
            }],
        )
        .expect("one method is well under the ceiling");

        let mut ctx = Ctx::buffered();
        let double = double_of(
            class,
            Value::null(),
            vec![("send".to_owned(), callable_of())],
        );
        for recipient in ["a@example.test", "b@example.test"] {
            let to = text(recipient);
            let answered = nvs_runtime::call_method(&mut ctx, double, "send", &[to], "a test")
                .expect("the trampoline answers")
                .expect("`send` is a row of the double's own class");
            dropped(answered);
            dropped(to);
        }

        called(&mut ctx, double, "send", None, None).expect("called at all");
        called(&mut ctx, double, "send", Some(2), None).expect("called exactly twice");
        for wrong in [1, 3] {
            let why = called(&mut ctx, double, "send", Some(wrong), None)
                .expect_err("the count is exact");
            assert!(
                why.contains(&format!("expected {wrong} call(s) to `send`")),
                "{why}"
            );
        }
        called(&mut ctx, double, "send", Some(1), Some("b@example.test"))
            .expect("one of the two calls names the second address");
        let why = called(&mut ctx, double, "send", None, Some("c@example.test"))
            .expect_err("no call names this address");
        assert!(why.contains("found 0"), "{why}");

        let why = never_called(&mut ctx, double, "send").expect_err("`send` was called");
        assert!(why.contains("`send` was called 2 time(s)"), "{why}");
        never_called(&mut ctx, double, "purge").expect("`purge` never was");
        called(&mut ctx, double, "purge", None, None).expect_err("so it was not called");
        dropped(double);
    }

    /// `assertEquals` and `assertEqualsDeep` share one comparison below the
    /// object row: over a table of scalar and list pairs they agree on every
    /// verdict, `assertEquals` quotes both sides, and `assertEqualsDeep` names
    /// the first index where two lists part.
    // covers: Core\Test::assertEquals, Core\Test::assertEqualsDeep
    #[test]
    fn assert_equals_and_assert_equals_deep_agree_below_the_object_row() {
        fn list(of: &[i64]) -> Value {
            let mut list = nvs_runtime::NvsArray::new();
            for n in of {
                list.append(Value::int(*n));
            }
            Value::array(list)
        }
        fn asserted(
            ctx: &mut Ctx,
            member: nvs_runtime::Helper,
            actual: Value,
            expected: Value,
        ) -> Result<(), String> {
            let args = [actual, expected, Value::null()];
            let answered = nvs_runtime::call(member, ctx, &args);
            dropped(actual);
            dropped(expected);
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }

        type Side = fn() -> Value;

        let mut ctx = Ctx::buffered();
        let pairs: [(Side, Side, bool); 6] = [
            (|| Value::int(7), || Value::int(7), true),
            (|| Value::int(7), || Value::int(8), false),
            (|| Value::null(), || Value::null(), true),
            (|| list(&[1, 2, 3]), || list(&[1, 2, 3]), true),
            (|| list(&[1, 2, 3]), || list(&[1, 9, 3]), false),
            (|| list(&[1, 2]), || list(&[1, 2, 3]), false),
        ];
        for (row, (actual, expected, equal)) in pairs.iter().enumerate() {
            let flat = asserted(
                &mut ctx,
                nvs_core_test_assert_equals::HELPER,
                actual(),
                expected(),
            );
            let deep = asserted(
                &mut ctx,
                nvs_core_test_assert_equals_deep::HELPER,
                actual(),
                expected(),
            );
            assert_eq!(flat.is_ok(), *equal, "row {row}: {flat:?}");
            assert_eq!(deep.is_ok(), *equal, "row {row}: {deep:?}");
        }

        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_equals::HELPER,
            Value::int(7),
            Value::int(8),
        )
        .expect_err("7 is not 8");
        assert!(why.contains("`$actual` is 7, `$expected` is 8"), "{why}");
        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_equals_deep::HELPER,
            list(&[1, 2, 3]),
            list(&[1, 9, 3]),
        )
        .expect_err("the lists part at index 1");
        assert!(
            why.contains("differ at `$actual[\"1\"]`: `$actual` is 2, `$expected` is 9"),
            "{why}"
        );
    }

    /// Two lists of the same `many` lists of one value, so each inner list has
    /// two owners.
    fn lists_with_two_owners(many: usize) -> [Value; 2] {
        let mut first = nvs_runtime::NvsArray::new();
        let mut second = nvs_runtime::NvsArray::new();
        for _ in 0..many {
            let mut inner = nvs_runtime::NvsArray::new();
            inner.append(Value::int(1));
            let inner = nvs_runtime::OwnedValue::from(inner);
            first.append(inner.clone().into_raw());
            second.append(inner.into_raw());
        }
        [Value::array(first), Value::array(second)]
    }

    /// A map of `keys` keys of `length` bytes, each to a list of the one `leaf`.
    fn map_of_long_keys(keys: usize, length: usize, leaf: i64) -> Value {
        let mut map = nvs_runtime::NvsArray::new();
        for key in 0..keys {
            let mut inner = nvs_runtime::NvsArray::new();
            inner.append(Value::int(leaf));
            let mut name = key.to_string();
            name.push_str(&"k".repeat(length));
            map.set(
                nvs_runtime::NvsStr::new(name.as_bytes()),
                Value::array(inner),
            );
        }
        Value::array(map)
    }

    /// A list of `many` references to one text of `length` bytes, or a map of
    /// them where `named`.
    fn one_text_many_times(many: usize, length: usize, named: bool) -> Value {
        let text = nvs_runtime::OwnedValue::text(&"a".repeat(length));
        let mut array = nvs_runtime::NvsArray::new();
        for at in 0..many {
            let entry = text.clone().into_raw();
            if named {
                array.set(nvs_runtime::NvsStr::new(format!("k{at}").as_bytes()), entry);
            } else {
                array.append(entry);
            }
        }
        Value::array(array)
    }

    /// The members that describe a request, a reply, a peer or a command copy
    /// each text of their arrays, and many entries may share one text. So each
    /// asks the memory limit for all copies before it makes the first one.
    // covers: Core\Test::request, Core\Test::run, Core\Test::answerCli
    // covers: Core\Test::answerHttp, Core\Test::answerSocket
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_described_exchange_stops_at_the_memory_limit() {
        use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in};

        /// A unit that frees its request and answers with no body.
        #[derive(Debug)]
        struct Silent;

        impl nvs_runtime::inproc::Answering for Silent {
            fn answer(
                &self,
                _ctx: &mut Ctx,
                _inbound: Box<nvs_runtime::Inbound>,
                _links: Option<std::sync::Arc<nvs_runtime::ModuleLinks>>,
            ) -> Result<nvs_runtime::inproc::Answered, String> {
                Ok(nvs_runtime::inproc::Answered::Door(204))
            }
        }

        let list = one_text_many_times(64, 256 << 10, false);
        let map = one_text_many_times(64, 256 << 10, true);
        let short = one_text_many_times(1 << 17, 1, false);
        // Small enough that the first copies fit, so the later ones are measured.
        let few = one_text_many_times(16, 256 << 10, false);
        let few_named = one_text_many_times(16, 256 << 10, true);
        // The map takes the one reference to `list`, and frees it below.
        let mut lines = nvs_runtime::NvsArray::new();
        lines.set(nvs_runtime::NvsStr::new(b"set-cookie"), list);
        let lines = Value::array(lines);
        let long = Value::text(&format!("/{}", "é".repeat(4 << 20)));
        // Two copies of 1 MiB fill a limit of 2 MiB exactly, and 1.5 MiB shows the second one.
        let media = Value::text(&"m".repeat(3 << 19));
        let empty = Value::array(nvs_runtime::NvsArray::new());
        let root = Value::text("/");
        let shop = Value::text("/shop");
        let url = Value::text("https://api.example.com/");
        let null = Value::null();

        let request = |slot: usize, held: Value| {
            let mut args = [null; 14];
            args[0] = Value::int(crate::router::method_case("POST").expect("a verb"));
            args[1] = root;
            args[2] = empty;
            args[4] = shop;
            args[5] = empty;
            args[6] = empty;
            args[9] = Value::unset();
            // A media type is read only beside a body.
            if slot == REQUEST_BODY_SLOTS.content_type {
                args[REQUEST_BODY_SLOTS.body] = root;
            }
            args[slot] = held;
            most_past_the_limit_in(|ctx| {
                nvs_runtime::inproc::scoped(&Silent, || {
                    if let Ok(answer) = nvs_runtime::call(nvs_core_test_request::HELPER, ctx, &args)
                    {
                        dropped(answer);
                    }
                });
            })
        };
        let http = |headers: Value, body: Value, url: Value| {
            let status = Value::uint(200);
            most_past_the_limit(
                nvs_core_test_answer_http::HELPER,
                &[
                    APPLICATION,
                    url,
                    status,
                    Value::unset(),
                    body,
                    headers,
                    null,
                ],
            )
        };
        let socket = |frames: Value| {
            most_past_the_limit(
                nvs_core_test_answer_socket::HELPER,
                &[APPLICATION, url, frames, null],
            )
        };
        let cli = |answers: Value| {
            most_past_the_limit(nvs_core_test_answer_cli::HELPER, &[APPLICATION, answers])
        };
        let command = |arguments: Value, input: Value| {
            most_past_the_limit(run::nvs_core_test_run::HELPER, &[arguments, input])
        };
        let past: Vec<(&str, usize)> = [
            ("a target", request(1, long)),
            ("headers", request(2, map)),
            ("captures", request(5, list)),
            ("short captures", request(5, short)),
            ("cookies", request(6, map)),
            ("few headers", request(2, few_named)),
            ("few captures", request(5, few)),
            ("few cookies", request(6, few_named)),
            ("a form", request(10, few_named)),
            ("a media type", request(11, media)),
            ("a multipart form", request(12, few_named)),
            ("a reply's headers", http(map, null, url)),
            ("a reply's lines of one header", http(lines, null, url)),
            ("a reply's body", http(empty, long, url)),
            ("a reply's URL", http(empty, null, long)),
            ("frames", socket(list)),
            ("answers", cli(list)),
            ("short answers", cli(short)),
            ("a command's arguments", command(list, null)),
            ("a command's input", command(empty, long)),
        ]
        .into_iter()
        .filter(|(_, most)| *most >= 256 << 10)
        .collect();
        for value in [
            map, short, few, few_named, lines, long, media, empty, root, shop, url,
        ] {
            dropped(value);
        }
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// A recorded call is asked for a header in any case, and the lower-case
    /// copy of the name asks the memory limit before it is made.
    // covers: Core\Test\SentRequest::header
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_header_name_of_a_recorded_call_stops_at_the_memory_limit() {
        let record = crate::instance::build(
            &SENT_REQUEST,
            [
                Value::int(crate::router::method_case("GET").expect("a verb")),
                Value::text("https://api.example.com/"),
                Value::array(nvs_runtime::NvsArray::new()),
                Value::bytes(nvs_runtime::NvsStr::new(b"")),
            ],
        );
        let name = Value::text(&"A".repeat(20 << 20));
        let past = crate::tests::limit::most_past_the_limit(
            nvs_core_test_sent_header::HELPER,
            &[record, name],
        );
        dropped(record);
        dropped(name);
        assert!(past < 256 << 10, "bytes past the limit: {past}");
    }

    /// `assertEqualsDeep` copies no entry of its two arrays, and asks the
    /// memory limit for the pairs it remembers, for the path it writes and for
    /// the message of the failure.
    // covers: Core\Test::assertEqualsDeep
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_deep_comparison_stops_at_the_memory_limit() {
        let none = Value::null();
        let [actual, actual_owner] = lists_with_two_owners(1 << 17);
        let [expected, expected_owner] = lists_with_two_owners(1 << 17);
        let message = Value::text(&"m".repeat(4 << 20));
        let equal = map_of_long_keys(64, 64 << 10, 1);
        let same = map_of_long_keys(64, 64 << 10, 1);
        let one = map_of_long_keys(1, 2 << 20, 1);
        let two = map_of_long_keys(1, 2 << 20, 2);
        let long = map_of_long_keys(1, 3 << 20, 1);
        let past: Vec<(&str, usize)> = [
            ("long keys", [equal, same, none]),
            ("a long path", [one, two, none]),
            ("two long keys", [one, long, none]),
            ("shared lists", [actual, expected, none]),
            ("a long message", [Value::int(1), Value::int(2), message]),
        ]
        .into_iter()
        .map(|(name, args)| {
            let deep = nvs_core_test_assert_equals_deep::HELPER;
            (name, crate::tests::limit::most_past_the_limit(deep, &args))
        })
        .filter(|(_, most)| *most >= 256 << 10)
        .collect();
        for value in [
            actual,
            actual_owner,
            expected,
            expected_owner,
            message,
            equal,
            same,
            one,
            two,
            long,
        ] {
            dropped(value);
        }
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// A failed assertion asks the memory limit before it writes the message
    /// that a body threw, the two texts of a snapshot, or the calls of a double.
    // covers: Core\Test::assertThrows, Core\Test::assertDoesNotThrow
    // covers: Core\Test::assertMatchesInline, Core\Test::assertCalled
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn the_message_of_a_failed_assertion_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit;

        /// What [`throws_long`] throws. It is the test's own, so only the
        /// member's copies count against a limit.
        static LONG: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| "m".repeat(3 << 19));

        /// A body that throws [`LONG`].
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver"
        )]
        unsafe extern "C" fn throws_long(
            ctx: *mut Ctx,
            args: *const Value,
            _out: *mut Value,
        ) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            ctx.set_pending_as(ThrownClass::Logic, LONG.as_str());
            nvs_runtime::THROWN
        }

        assert_eq!(LONG.len(), 3 << 19);
        let null = Value::null();
        let body = body_of(throws_long);
        // Each of these bytes is written as six in a quoted text.
        let snapshot = Value::text(&"\u{7f}".repeat(1 << 20));

        let mut interface = nvs_runtime::ClassTable::new();
        let id = interface.define("Ledger", &[] as &[&str], &[]);
        let class = descriptor_for(
            "double",
            interface.desc(id),
            None,
            &[Answer {
                name: "send".to_owned(),
                arity: 1,
                params: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                delegated: None,
            }],
        )
        .expect("one method is well under the ceiling");
        let double = double_of(
            class,
            Value::null(),
            vec![("send".to_owned(), callable_of())],
        );
        let to = Value::text(&"é".repeat(SHOWN_CHARS));
        let receiver = double.obj_ptr().expect("a double is an object");
        for _ in 0..1 << 14 {
            record(receiver, "send", &[to]);
        }
        let method = Value::text("send");
        let many = one_text_many_times(1 << 14, SHOWN_CHARS, false);

        let past: Vec<(&str, usize)> = [
            (
                "a thrown message",
                most_past_the_limit(nvs_core_test_assert_does_not_throw::HELPER, &[body, null]),
            ),
            (
                "a snapshot",
                most_past_the_limit(
                    nvs_core_test_assert_matches_inline::HELPER,
                    &[Value::int(1), snapshot, null],
                ),
            ),
            (
                "the calls of a double",
                most_past_the_limit(
                    nvs_core_test_assert_called::HELPER,
                    &[double, method, Value::uint(1), null, null],
                ),
            ),
            (
                "the arguments of `with`",
                most_past_the_limit(
                    nvs_core_test_assert_called::HELPER,
                    &[double, method, null, many, null],
                ),
            ),
        ]
        .into_iter()
        .filter(|(_, most)| *most >= 256 << 10)
        .collect();
        for value in [body, snapshot, double, to, method, many] {
            dropped(value);
        }
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// `assertEqualsDeep` reads the deadline as it walks, so `cpu_time` ends a
    /// comparison of two large values.
    // covers: Core\Test::assertEqualsDeep
    #[test]
    fn a_deep_comparison_stops_at_the_deadline() {
        let (actual, expected) = (map_of_long_keys(4, 16, 1), map_of_long_keys(4, 16, 1));
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let answered = nvs_runtime::call(
            nvs_core_test_assert_equals_deep::HELPER,
            &mut ctx,
            &[actual, expected, Value::null()],
        );
        dropped(actual);
        dropped(expected);
        assert_eq!(answered.map(|_| ()), Err(nvs_runtime::FATAL));
    }

    /// A list and a map with the same decimal keys are equal, and a failure
    /// names the whole path through both.
    // covers: Core\Test::assertEqualsDeep
    #[test]
    fn a_deep_comparison_reads_a_list_and_a_map_with_the_same_keys_as_equal() {
        fn nested(as_map: bool, leaf: i64) -> Value {
            let mut inner = nvs_runtime::NvsArray::new();
            if as_map {
                // An array that had a string key stays a map without it.
                inner.set(nvs_runtime::NvsStr::new(b"extra"), Value::null());
                inner.set(nvs_runtime::NvsStr::new(b"0"), Value::int(leaf));
                inner.unset(b"extra");
            } else {
                inner.append(Value::int(leaf));
            }
            let mut outer = nvs_runtime::NvsArray::new();
            outer.set(nvs_runtime::NvsStr::new(b"rows"), Value::array(inner));
            Value::array(outer)
        }
        let mut ctx = Ctx::buffered();
        let mut deep = |actual: Value, expected: Value| {
            let args = [actual, expected, Value::null()];
            let answered =
                nvs_runtime::call(nvs_core_test_assert_equals_deep::HELPER, &mut ctx, &args);
            dropped(actual);
            dropped(expected);
            answered.map(dropped).map_err(|_| {
                ctx.take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()
            })
        };
        assert_eq!(deep(nested(false, 1), nested(true, 1)), Ok(()));
        let why = deep(nested(false, 1), nested(true, 2)).expect_err("1 is not 2");
        assert!(
            why.contains("differ at `$actual[\"rows\"][\"0\"]`: `$actual` is 1, `$expected` is 2"),
            "{why}"
        );
    }

    /// `assertCount` passes on the exact count and fails one entry either
    /// side of it, and `assertContains` finds a value by the equality
    /// semantics' numeric row, so `[1.0, 2.5]` contains `1` and not `3`. Both
    /// failures name the subject's count.
    // covers: Core\Test::assertCount, Core\Test::assertContains
    #[test]
    fn assert_count_bounds_the_count_and_assert_contains_finds_across_the_numeric_row() {
        fn asserted(
            ctx: &mut Ctx,
            member: nvs_runtime::Helper,
            actual: Value,
            expected: Value,
        ) -> Result<(), String> {
            let args = [actual, expected, Value::null()];
            let answered = nvs_runtime::call(member, ctx, &args);
            dropped(actual);
            dropped(expected);
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }
        fn floats(of: &[f64]) -> Value {
            let mut list = nvs_runtime::NvsArray::new();
            for n in of {
                list.append(Value::float(*n));
            }
            Value::array(list)
        }

        let mut ctx = Ctx::buffered();
        for (expected, holds) in [(1, false), (2, true), (3, false)] {
            let answered = asserted(
                &mut ctx,
                nvs_core_test_assert_count::HELPER,
                floats(&[1.0, 2.5]),
                Value::uint(expected),
            );
            assert_eq!(answered.is_ok(), holds, "{expected}: {answered:?}");
        }
        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_count::HELPER,
            floats(&[]),
            Value::uint(1),
        )
        .expect_err("an empty list has no entries");
        assert!(
            why.contains("`$actual` holds 0 entries, `$expected` is 1"),
            "{why}"
        );

        asserted(
            &mut ctx,
            nvs_core_test_assert_contains::HELPER,
            floats(&[1.0, 2.5]),
            Value::int(1),
        )
        .expect("1.0 is 1 under the numeric row");
        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_contains::HELPER,
            floats(&[1.0, 2.5]),
            Value::int(3),
        )
        .expect_err("no entry is 3");
        assert!(
            why.contains("`$actual` holds 2 entries and none is `$expected`, which is 3"),
            "{why}"
        );
    }

    /// `assertNull` holds for `null` alone: `0`, `false`, `""` and an empty
    /// array are falsy and still fail. `assertSame` compares by
    /// `nvs_runtime::identity`'s rows, so two separately built equal strings
    /// and arrays hold, and `1` beside `1.0` holds because the numeric row is
    /// one domain, where PHP's `===` says `false`. Both failures render the
    /// subjects they judged.
    // covers: Core\Test::assertNull, Core\Test::assertSame
    #[test]
    fn assert_null_holds_for_null_alone_and_assert_same_reads_one_numeric_domain() {
        fn asserted(
            ctx: &mut Ctx,
            member: nvs_runtime::Helper,
            args: &[Value],
        ) -> Result<(), String> {
            let answered = nvs_runtime::call(member, ctx, args);
            for arg in args {
                dropped(*arg);
            }
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }
        fn text(of: &str) -> Value {
            Value::text(of)
        }
        fn list(of: &[i64]) -> Value {
            let mut list = nvs_runtime::NvsArray::new();
            for n in of {
                list.append(Value::int(*n));
            }
            Value::array(list)
        }

        let mut ctx = Ctx::buffered();
        asserted(
            &mut ctx,
            nvs_core_test_assert_null::HELPER,
            &[Value::null(), Value::null()],
        )
        .expect("null is null");
        type Subject = fn() -> Value;
        let falsy: [(Subject, &str); 4] = [
            (|| Value::int(0), "`$actual` is 0"),
            (|| Value::bool(false), "`$actual` is false"),
            (|| text(""), "`$actual` is \"\""),
            (|| list(&[]), "`$actual` is an array of 0"),
        ];
        for (subject, reported) in falsy {
            let why = asserted(
                &mut ctx,
                nvs_core_test_assert_null::HELPER,
                &[subject(), Value::null()],
            )
            .expect_err("a falsy value is not null");
            assert!(why.contains(reported), "{why}");
        }

        asserted(
            &mut ctx,
            nvs_core_test_assert_same::HELPER,
            &[text("10"), text("10"), Value::null()],
        )
        .expect("two strings with the same bytes are identical");
        asserted(
            &mut ctx,
            nvs_core_test_assert_same::HELPER,
            &[list(&[1, 2, 3]), list(&[1, 2, 3]), Value::null()],
        )
        .expect("two arrays with identical entries are identical");
        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_same::HELPER,
            &[text("010"), text("10"), Value::null()],
        )
        .expect_err("the strings differ");
        assert!(
            why.contains("`$actual` is \"010\", `$expected` is \"10\""),
            "{why}"
        );
        asserted(
            &mut ctx,
            nvs_core_test_assert_same::HELPER,
            &[Value::int(1), Value::float(1.0), Value::null()],
        )
        .expect("1 and 1.0 are one value of the numeric domain");
        let why = asserted(
            &mut ctx,
            nvs_core_test_assert_same::HELPER,
            &[Value::int(1), Value::float(1.5), Value::null()],
        )
        .expect_err("1 is not 1.5");
        assert!(why.contains("`$actual` is 1, `$expected` is 1.5"), "{why}");
    }

    /// Calls `member` with `args` and no message, drops them, and returns the
    /// failure's text.
    fn judged(ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]) -> Result<(), String> {
        let mut given = args.to_vec();
        given.push(Value::null());
        let answered = nvs_runtime::call(member, ctx, &given);
        for arg in args {
            dropped(*arg);
        }
        match answered {
            Ok(null) => {
                dropped(null);
                Ok(())
            }
            Err(_) => Err(ctx
                .take_pending()
                .expect("a failed assertion says why")
                .into_owned()),
        }
    }

    /// `assertFalse` holds for `false` alone. `assertNotNull` holds for every
    /// value but `null`, the falsy ones included.
    // covers: Core\Test::assertFalse, Core\Test::assertNotNull
    #[test]
    fn assert_false_and_assert_not_null_judge_their_one_subject() {
        let mut ctx = Ctx::buffered();
        judged(
            &mut ctx,
            nvs_core_test_assert_false::HELPER,
            &[Value::bool(false)],
        )
        .expect("false is false");
        let why = judged(
            &mut ctx,
            nvs_core_test_assert_false::HELPER,
            &[Value::bool(true)],
        )
        .expect_err("true is not false");
        assert_eq!(why, "Core\\Test::assertFalse failed: `$actual` is true");

        for subject in [
            Value::int(0),
            Value::bool(false),
            Value::text(""),
            Value::array(nvs_runtime::NvsArray::new()),
        ] {
            judged(&mut ctx, nvs_core_test_assert_not_null::HELPER, &[subject])
                .expect("a falsy value is not null");
        }
        let why = judged(
            &mut ctx,
            nvs_core_test_assert_not_null::HELPER,
            &[Value::null()],
        )
        .expect_err("null is null");
        assert_eq!(why, "Core\\Test::assertNotNull failed: `$actual` is null");
    }

    /// The two negated members hold exactly where `assertSame` and
    /// `assertEquals` fail, `1` beside `1.0` included, and a failure names both
    /// sides and the one value they share.
    // covers: Core\Test::assertNotSame, Core\Test::assertNotEquals
    #[test]
    fn assert_not_same_and_assert_not_equals_show_both_sides() {
        type Side = fn() -> Value;
        let mut ctx = Ctx::buffered();
        let members = [
            (
                "assertNotSame",
                nvs_core_test_assert_not_same::HELPER,
                nvs_core_test_assert_same::HELPER,
            ),
            (
                "assertNotEquals",
                nvs_core_test_assert_not_equals::HELPER,
                nvs_core_test_assert_equals::HELPER,
            ),
        ];
        let pairs: [(Side, Side, Option<&str>); 5] = [
            (|| Value::int(7), || Value::int(8), None),
            (|| Value::text("a"), || Value::text("b"), None),
            (|| Value::int(7), || Value::int(7), Some("7")),
            (|| Value::int(1), || Value::float(1.0), Some("1")),
            (|| Value::text("a"), || Value::text("a"), Some("\"a\"")),
        ];
        for (name, negated, plain) in members {
            for (actual, expected, shared) in pairs {
                let plain = judged(&mut ctx, plain, &[actual(), expected()]);
                assert_eq!(plain.is_ok(), shared.is_some(), "{name}: {plain:?}");
                let answered = judged(&mut ctx, negated, &[actual(), expected()]);
                let wanted = shared.map_or(Ok(()), |shared| {
                    Err(format!(
                        "Core\\Test::{name} failed: `$actual` and `$expected` are both {shared}"
                    ))
                });
                assert_eq!(answered, wanted);
            }
        }
    }

    /// The four ordering members, and what each one says of a pair whose
    /// `$actual` is less than, equal to and greater than its `$limit`.
    const ORDERING: [(&str, nvs_runtime::Helper, [bool; 3]); 4] = [
        (
            "assertGreaterThan",
            nvs_core_test_assert_greater_than::HELPER,
            [false, false, true],
        ),
        (
            "assertGreaterThanOrEqual",
            nvs_core_test_assert_greater_than_or_equal::HELPER,
            [false, true, true],
        ),
        (
            "assertLessThan",
            nvs_core_test_assert_less_than::HELPER,
            [true, false, false],
        ),
        (
            "assertLessThanOrEqual",
            nvs_core_test_assert_less_than_or_equal::HELPER,
            [true, true, false],
        ),
    ];

    /// Each ordering member agrees with its operator below, at and above the
    /// limit, for every number type, a `bool` and a `Comparable` object. A
    /// `NaN` on either side fails all four. A pair with no order throws, and
    /// the throw is not a failed assertion.
    // covers: Core\Test::assertGreaterThan, Core\Test::assertGreaterThanOrEqual
    // covers: Core\Test::assertLessThan, Core\Test::assertLessThanOrEqual
    #[test]
    fn ordering_members_pass_and_fail_at_the_boundary() {
        type Side = fn() -> Value;
        let mut ctx = Ctx::buffered();
        // Each row is a value below the limit, the limit, and one above it.
        let rows: [[Side; 3]; 5] = [
            [|| Value::int(-1), || Value::int(0), || Value::int(1)],
            [
                || Value::uint(u64::MAX - 2),
                || Value::uint(u64::MAX - 1),
                || Value::uint(u64::MAX),
            ],
            [|| Value::float(0.5), || Value::int(1), || Value::float(1.5)],
            // `bool` has two values, so the limit is `true` and nothing is above it.
            [
                || Value::bool(false),
                || Value::bool(true),
                || Value::bool(true),
            ],
            [
                || crate::time::duration_of(1),
                || crate::time::duration_of(2),
                || crate::time::duration_of(3),
            ],
        ];
        for (name, member, holds) in ORDERING {
            for (row, sides) in rows.iter().enumerate() {
                for (at, side) in sides.iter().enumerate() {
                    let at = if row == 3 { at.min(1) } else { at };
                    let answered = judged(&mut ctx, member, &[side(), sides[1]()]);
                    assert_eq!(
                        answered.is_ok(),
                        holds[at],
                        "{name}, row {row}: {answered:?}"
                    );
                }
            }
            for (actual, limit) in [(f64::NAN, 1.0), (1.0, f64::NAN), (f64::NAN, f64::NAN)] {
                judged(
                    &mut ctx,
                    member,
                    &[Value::float(actual), Value::float(limit)],
                )
                .expect_err("`NaN` has no order");
            }
            let why = judged(&mut ctx, member, &[Value::text("a"), Value::text("b")])
                .expect_err("two strings have no order");
            assert!(
                why.starts_with("no ordering for a `string` against a `string`"),
                "{why}"
            );
        }
    }

    /// A failed ordering member names both values by parameter, so a reader
    /// sees by how much the check missed.
    // covers: Core\Test::assertGreaterThan, Core\Test::assertGreaterThanOrEqual
    // covers: Core\Test::assertLessThan, Core\Test::assertLessThanOrEqual
    #[test]
    fn ordering_members_show_both_values() {
        let mut ctx = Ctx::buffered();
        for (name, member, [below, ..]) in ORDERING {
            let (actual, limit) = if below { (9, 7) } else { (7, 9) };
            let why = judged(&mut ctx, member, &[Value::int(actual), Value::int(limit)])
                .expect_err("the pair is on the wrong side of the limit");
            assert_eq!(
                why,
                format!("Core\\Test::{name} failed: `$actual` is {actual}, `$limit` is {limit}")
            );
        }
    }

    /// The four ordering rows take one type variable twice and then the
    /// options bag, with the second operand named `$limit`.
    #[test]
    fn every_ordering_member_takes_one_type_and_a_limit() {
        for (name, ..) in ORDERING {
            let method = CLASS
                .methods
                .iter()
                .find(|method| method.name == name)
                .unwrap_or_else(|| panic!("`{name}` is registered"));
            assert_eq!(method.names, &["actual", "limit"], "`{name}`");
            assert!(
                matches!(
                    method.params,
                    [CoreTy::Var("T"), CoreTy::Var("T"), CoreTy::Options(_)]
                ),
                "`{name}` should bind both operands to one type variable"
            );
        }
    }

    /// The two substring members make `Core\Str::contains`'s match: it is
    /// case-sensitive and starts and ends on a grapheme boundary. A failure
    /// quotes both strings, and the negated one counts characters to the match.
    // covers: Core\Test::assertContainsText, Core\Test::assertNotContainsText
    #[test]
    fn assert_contains_text_matches_like_str_contains_and_shows_both_sides() {
        let mut ctx = Ctx::buffered();
        // `e` is not in a decomposed `é`, and the match in the last row is at
        // character 1 and byte 3.
        let rows: [(&str, &str, Option<usize>); 5] = [
            ("the list is empty", "list", Some(4)),
            ("the list is empty", "List", None),
            ("the list is empty", "lost", None),
            ("cafe\u{301}", "e", None),
            ("e\u{301}x", "x", Some(1)),
        ];
        for (actual, needle, at) in rows {
            let sides = format!("`$actual` is \"{actual}\", `$needle` is \"{needle}\"");
            let answered = judged(
                &mut ctx,
                nvs_core_test_assert_contains_text::HELPER,
                &[Value::text(actual), Value::text(needle)],
            );
            let wanted = match at {
                Some(_) => Ok(()),
                None => Err(format!(
                    "Core\\Test::assertContainsText failed: `$actual` does not contain \
                     `$needle`: {sides}"
                )),
            };
            assert_eq!(answered, wanted);
            let answered = judged(
                &mut ctx,
                nvs_core_test_assert_not_contains_text::HELPER,
                &[Value::text(actual), Value::text(needle)],
            );
            let wanted = match at {
                None => Ok(()),
                Some(at) => Err(format!(
                    "Core\\Test::assertNotContainsText failed: `$actual` contains `$needle` at \
                     character {at}: {sides}"
                )),
            };
            assert_eq!(answered, wanted);
        }
    }

    /// Every string contains the empty one, so an empty needle would make
    /// `assertContainsText` check nothing. Both members fail on it.
    // covers: Core\Test::assertContainsText, Core\Test::assertNotContainsText
    #[test]
    fn an_empty_needle_fails_both_contains_text_members() {
        let mut ctx = Ctx::buffered();
        for member in [
            nvs_core_test_assert_contains_text::HELPER,
            nvs_core_test_assert_not_contains_text::HELPER,
        ] {
            for actual in ["", "text"] {
                let why = judged(&mut ctx, member, &[Value::text(actual), Value::text("")])
                    .expect_err("an empty needle checks nothing");
                assert!(why.ends_with(" failed: `$needle` is empty"), "{why}");
            }
        }
    }

    /// `assertHasText` and `assertNoText` are each other's negation, and count
    /// Unicode white space as no text, the non-breaking space included. A
    /// failure says which kind of no text it found, or quotes the text.
    // covers: Core\Test::assertHasText, Core\Test::assertNoText
    #[test]
    fn assert_has_text_counts_unicode_whitespace_as_no_text() {
        let mut ctx = Ctx::buffered();
        let rows: [(Option<&str>, Result<(), &str>); 7] = [
            (None, Err("`$actual` is null")),
            (Some(""), Err("`$actual` is empty")),
            (
                Some(" \n\t"),
                Err("`$actual` is only whitespace: \" \n\t\""),
            ),
            (
                Some("\u{a0}"),
                Err("`$actual` is only whitespace: \"\u{a0}\""),
            ),
            (
                Some("\u{2003}\u{3000}"),
                Err("`$actual` is only whitespace: \"\u{2003}\u{3000}\""),
            ),
            (Some("a"), Ok(())),
            (Some("\u{a0}0 "), Ok(())),
        ];
        for (subject, has) in rows {
            let value = || subject.map_or_else(Value::null, Value::text);
            let answered = judged(&mut ctx, nvs_core_test_assert_has_text::HELPER, &[value()]);
            assert_eq!(
                answered,
                has.map_err(|why| format!("Core\\Test::assertHasText failed: {why}"))
            );
            let answered = judged(&mut ctx, nvs_core_test_assert_no_text::HELPER, &[value()]);
            let wanted = match has {
                Err(_) => Ok(()),
                Ok(()) => Err(format!(
                    "Core\\Test::assertNoText failed: `$actual` has text: \"{}\"",
                    subject.unwrap_or_default()
                )),
            };
            assert_eq!(answered, wanted);
        }
    }

    /// `assertMatchesInline` holds when `Core\Debug::render`'s text is the
    /// snapshot byte for byte, and records nothing. A mismatch, including the
    /// empty snapshot the `--update` workflow starts from, quotes both texts
    /// and leaves one `SnapshotMismatch` per failure for the runner to join.
    // covers: Core\Test::assertMatchesInline
    #[test]
    fn assert_matches_inline_compares_the_rendering_and_records_each_mismatch() {
        fn matched(ctx: &mut Ctx, actual: Value, snapshot: &str) -> Result<(), String> {
            let expected = Value::text(snapshot);
            let args = [actual, expected, Value::null()];
            let answered =
                nvs_runtime::call(nvs_core_test_assert_matches_inline::HELPER, ctx, &args);
            dropped(actual);
            dropped(expected);
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }

        let mut ctx = Ctx::buffered();
        matched(&mut ctx, Value::int(7), "int(7)").expect("7 renders as int(7)");
        assert!(ctx.take_snapshot_mismatches().is_empty());

        let why = matched(&mut ctx, Value::int(7), "int(8)").expect_err("7 is not int(8)");
        assert!(
            why.contains("the rendering is \"int(7)\", and the snapshot holds \"int(8)\""),
            "{why}"
        );
        let why = matched(&mut ctx, Value::bool(true), "").expect_err("nothing matches \"\"");
        assert!(why.contains("the snapshot holds \"\""), "{why}");

        let recorded: Vec<(String, String)> = ctx
            .take_snapshot_mismatches()
            .into_iter()
            .map(|m| (m.expected, m.produced))
            .collect();
        assert_eq!(
            recorded,
            [
                ("int(8)".to_owned(), "int(7)".to_owned()),
                (String::new(), "bool(true)".to_owned()),
            ]
        );
    }

    /// The three members that take a `callable` judge how it ended.
    /// `assertDoesNotThrow` holds for a body that returned and turns a body's
    /// throw into its own failure quoting the message. `assertCompletes` throws
    /// before it calls the body where no clock is fixed, and where one is, moves
    /// it by `within` before the body reads it. `assertThrows` fails a body that
    /// returned, naming the class it expected. Judging a throw's class needs an
    /// exception class table, so the examples and the hostile case pin that half
    /// from Novis.
    // covers: Core\Test::assertDoesNotThrow, Core\Test::assertCompletes, Core\Test::assertThrows
    #[test]
    fn every_member_taking_a_body_judges_it_by_how_it_ended() {
        use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

        static RAN: AtomicUsize = AtomicUsize::new(0);
        static SAW: AtomicI64 = AtomicI64::new(-1);

        /// `fn (): void => {}`, counting its calls and recording the fixed
        /// clock it read.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn returns(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            let ctx = unsafe { &mut *ctx };
            RAN.fetch_add(1, Ordering::SeqCst);
            let nanos = ctx
                .fixed_clock()
                .map_or(-1, |at| i64::try_from(at).unwrap_or(-2));
            SAW.store(nanos, Ordering::SeqCst);
            unsafe {
                drop(nvs_runtime::OwnedValue::from_raw(*args));
                out.write(Value::null());
            }
            nvs_runtime::OK
        }

        /// A body that throws: `Core\Test::advance(1ns)` on a context with no
        /// fixed clock, whose status it passes on.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn throws(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            let by = crate::time::duration_of(1);
            let answered = nvs_runtime::call(nvs_core_test_advance::HELPER, ctx, &[by]);
            dropped(by);
            match answered {
                Ok(value) => {
                    unsafe { out.write(value) };
                    nvs_runtime::OK
                }
                Err(status) => status,
            }
        }

        fn judged(
            ctx: &mut Ctx,
            member: nvs_runtime::Helper,
            args: &[Value],
        ) -> Result<(), String> {
            let answered = nvs_runtime::call(member, ctx, args);
            for arg in args {
                dropped(*arg);
            }
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }

        let mut ctx = Ctx::buffered();
        judged(
            &mut ctx,
            nvs_core_test_assert_does_not_throw::HELPER,
            &[body_of(returns), Value::null()],
        )
        .expect("a body that returned threw nothing");
        assert_eq!(RAN.load(Ordering::SeqCst), 1);
        let why = judged(
            &mut ctx,
            nvs_core_test_assert_does_not_throw::HELPER,
            &[body_of(throws), Value::null()],
        )
        .expect_err("the body threw");
        assert!(
            why.contains("`$body` threw: Core\\Test::advance(): this test declared no `at:`"),
            "{why}"
        );

        let why = judged(
            &mut ctx,
            nvs_core_test_assert_completes::HELPER,
            &[
                body_of(returns),
                crate::time::duration_of(50_000_000),
                Value::null(),
            ],
        )
        .expect_err("no clock is fixed");
        assert!(
            why.contains("no fixed clock to spend `within` against"),
            "{why}"
        );
        assert_eq!(RAN.load(Ordering::SeqCst), 1, "the refused body never ran");

        ctx.set_fixed_clock(0);
        judged(
            &mut ctx,
            nvs_core_test_assert_completes::HELPER,
            &[
                body_of(returns),
                crate::time::duration_of(50_000_000),
                Value::null(),
            ],
        )
        .expect("a body that returned left no task running");
        assert_eq!(RAN.load(Ordering::SeqCst), 2);
        assert_eq!(
            SAW.load(Ordering::SeqCst),
            50_000_000,
            "the clock moved first"
        );
        assert_eq!(ctx.fixed_clock(), Some(50_000_000));

        let mut bare = Ctx::buffered();
        let expected = || Value::text("LogicError");
        let why = judged(
            &mut bare,
            nvs_core_test_assert_throws::HELPER,
            &[body_of(returns), expected(), Value::null()],
        )
        .expect_err("the body returned");
        assert!(
            why.contains("`$body` returned without throwing LogicError"),
            "{why}"
        );
        assert_eq!(RAN.load(Ordering::SeqCst), 3);
    }

    /// A `fn (): void` callable whose body is `invoke`. The table is made once
    /// per `invoke` and test thread, and [`BODY_TABLES`] frees it when the
    /// thread ends: a descriptor's address is its identity and it must outlive
    /// every instance made from it, and every test releases its callables
    /// before it returns.
    fn body_of(invoke: nvs_runtime::NvsFn) -> Value {
        let (table, id) = BODY_TABLES.with(|tables| {
            let mut tables = tables.borrow_mut();
            let (table, id) = tables
                .entry(invoke as usize)
                .or_insert_with(|| body_table(invoke));
            (std::ptr::from_ref::<nvs_runtime::ClassTable>(table), *id)
        });
        #[expect(
            unsafe_code,
            reason = "the table is boxed in `BODY_TABLES`, which frees it only \
                      when this thread ends, and every value made from it is \
                      released before the test returns"
        )]
        let table: &'static nvs_runtime::ClassTable = unsafe { &*table };
        #[expect(
            unsafe_code,
            reason = "the table above outlives every instance made from it — \
                      `NvsObj::new`'s whole obligation"
        )]
        let object = unsafe { nvs_runtime::NvsObj::new(table.desc(id)) };
        object.set_field(nvs_runtime::CALLABLE_ARITY_SLOT, Value::int(0));
        object.set_field(nvs_runtime::CALLABLE_PARAM_TAGS_SLOT, Value::int(0));
        Value::object(object)
    }

    thread_local! {
        /// The class table [`body_of`] makes for each `invoke`, keyed by its
        /// address, freed when the test thread ends.
        static BODY_TABLES: std::cell::RefCell<
            std::collections::HashMap<
                usize,
                (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId),
            >,
        > = std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The one-class table of a `fn (): void` callable whose body is `invoke`.
    fn body_table(
        invoke: nvs_runtime::NvsFn,
    ) -> (Box<nvs_runtime::ClassTable>, nvs_runtime::ClassId) {
        let mut table = nvs_runtime::ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: nvs_runtime::CALLABLE_INVOKE.into(),
                    code: (invoke as *const ()).cast(),
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        table.set_callable(id);
        (Box::new(table), id)
    }

    /// `assertTrue` holds for `true` and fails for `false`, with the `message`
    /// option in front of the failure. `expectFailure` discharges every failure
    /// its body recorded, caught or thrown, keeps the passing entries, and
    /// fails a body that failed nothing. `answerCli` adds its lines to the
    /// tail of the queue the `Core\Cli` prompts read.
    // covers: Core\Test::assertTrue, Core\Test::expectFailure, Core\Test::answerCli
    #[test]
    fn assert_true_expect_failure_and_answer_cli_write_the_ledger_and_the_queue() {
        /// How many failures [`fails_and_catches`] records. Twenty thousand
        /// shows that discharging them takes linear time. Under Miri, which
        /// checks no running time, two failures and the check that holds after
        /// them reach every branch of the discharge.
        const CAUGHT: usize = if cfg!(miri) { 2 } else { 20_000 };

        fn asserted(ctx: &mut Ctx, actual: bool, message: Option<&str>) -> Result<(), String> {
            let message = message.map_or(Value::null(), Value::text);
            let answered = nvs_runtime::call(
                nvs_core_test_assert_true::HELPER,
                ctx,
                &[Value::bool(actual), message],
            );
            dropped(message);
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }

        /// A body that fails and catches [`CAUGHT`] assertions, and holds one.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn fails_and_catches(
            ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            for _ in 0..CAUGHT {
                assert!(asserted(ctx, false, None).is_err());
            }
            assert!(asserted(ctx, true, None).is_ok());
            unsafe { out.write(Value::null()) };
            nvs_runtime::OK
        }

        /// A body whose one failed assertion is thrown out of it.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn throws_a_failure(
            ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            match nvs_runtime::call(
                nvs_core_test_assert_true::HELPER,
                ctx,
                &[Value::bool(false), Value::null()],
            ) {
                Ok(value) => {
                    unsafe { out.write(value) };
                    nvs_runtime::OK
                }
                Err(status) => status,
            }
        }

        /// A body that fails and catches one assertion, and then throws the
        /// `LogicError` `Core\Test::advance(1ns)` throws with no fixed clock.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn fails_then_throws(
            ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            assert!(asserted(ctx, false, None).is_err());
            let by = crate::time::duration_of(1);
            let answered = nvs_runtime::call(nvs_core_test_advance::HELPER, ctx, &[by]);
            dropped(by);
            match answered {
                Ok(value) => {
                    unsafe { out.write(value) };
                    nvs_runtime::OK
                }
                Err(status) => status,
            }
        }

        /// A body whose one assertion holds.
        #[expect(
            unsafe_code,
            reason = "`call_callable` passes a live context and exactly one retained \
                      value, the receiver, and `abi::call` passes the address of a \
                      live `Value` for the result"
        )]
        unsafe extern "C" fn holds(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            let ctx = unsafe { &mut *ctx };
            unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args)) };
            assert!(asserted(ctx, true, None).is_ok());
            unsafe { out.write(Value::null()) };
            nvs_runtime::OK
        }

        fn expected(ctx: &mut Ctx, invoke: nvs_runtime::NvsFn) -> Result<(), String> {
            let body = body_of(invoke);
            let answered = nvs_runtime::call(nvs_core_test_expect_failure::HELPER, ctx, &[body]);
            dropped(body);
            match answered {
                Ok(null) => {
                    dropped(null);
                    Ok(())
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("a failed assertion says why")
                    .into_owned()),
            }
        }

        let mut ctx = Ctx::buffered();
        ctx.set_owned_by_test();
        asserted(&mut ctx, true, None).expect("true holds");
        let why = asserted(&mut ctx, false, None).expect_err("false fails");
        assert_eq!(why, "Core\\Test::assertTrue failed: `$actual` is false");
        let why = asserted(&mut ctx, false, Some("the cart is empty")).expect_err("false fails");
        assert_eq!(
            why,
            "the cart is empty: Core\\Test::assertTrue failed: `$actual` is false"
        );
        let ledger = ctx.take_assertions();
        assert_eq!(ledger.len(), 3, "a check that holds is recorded too");
        assert!(ledger.iter().all(|entry| entry.member == "assertTrue"));
        assert_eq!(
            ledger
                .iter()
                .filter(|entry| entry.failure.is_some())
                .count(),
            2
        );

        expected(&mut ctx, fails_and_catches).expect("the body failed");
        let ledger = ctx.take_assertions();
        assert_eq!(
            ledger
                .iter()
                .map(|entry| (entry.member, entry.failure.is_some()))
                .collect::<Vec<_>>(),
            [("assertTrue", false), ("expectFailure", false)],
            "every caught failure is discharged and the check that held stays"
        );

        expected(&mut ctx, throws_a_failure).expect("the thrown failure is consumed");
        assert!(ctx.take_pending().is_none(), "nothing is left pending");
        let why = expected(&mut ctx, fails_then_throws)
            .expect_err("a throw that is not the failure propagates");
        assert!(why.contains("this test declared no `at:`"), "{why}");
        let why = expected(&mut ctx, holds).expect_err("the body failed nothing");
        assert_eq!(
            why,
            "Core\\Test::expectFailure failed: the callable ran without a failed assertion"
        );
        let ledger = ctx.take_assertions();
        assert_eq!(
            ledger
                .iter()
                .filter_map(|entry| entry.failure.as_ref().map(|_| entry.member))
                .collect::<Vec<_>>(),
            ["expectFailure"],
            "the only failure left is the one expectFailure recorded itself"
        );

        fn scripted(ctx: &mut Ctx, lines: &[&str]) {
            let mut list = nvs_runtime::NvsArray::new();
            for line in lines {
                list.append(Value::text(line));
            }
            let list = Value::array(list);
            let answered =
                nvs_runtime::call(nvs_core_test_answer_cli::HELPER, ctx, &[APPLICATION, list]);
            dropped(list);
            dropped(answered.expect("scripting answers never throws"));
        }
        let mut ctx = Ctx::buffered();
        assert!(!ctx.has_scripted_answer());
        scripted(&mut ctx, &["Ana", ""]);
        scripted(&mut ctx, &[]);
        scripted(&mut ctx, &["y"]);
        let drained: Vec<_> = std::iter::from_fn(|| ctx.take_scripted_answer()).collect();
        assert_eq!(drained, ["Ana", "", "y"], "each call adds to the tail");
    }
}
