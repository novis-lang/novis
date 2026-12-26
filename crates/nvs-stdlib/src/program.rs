//! `Core\Program` — `rule:programs/classes`' class query beside `rule:programs/program-id`'s program
//! identity: one member the compiler answers and one that is the only reason this module runs at all.
//!
//! # Why `classes()` never runs
//!
//! [`crate::attributes`] is the other class the compiler answers for, and the reason is the same:
//! `rule:programs/classes` says the compiler answers the query, because the list is known before the
//! program starts. The answer is decided by `nvs_hir::implementors` over a graph the whole program is
//! already in, so there is no lookup left for a helper to perform, and `nvs_types::program` is where
//! the query is checked. The symbols below therefore name a body that exists only so
//! [`crate::symbols`] — `crate::address_of`, in fact — can hand the JIT an address for every
//! registered member without a second rule about which rows are exempt. Reaching it is a compiler
//! bug, and the body says so and aborts rather than answering plausibly.
//!
//! # Why `id()` is the one member here that cannot be folded
//!
//! `rule:programs/program-id` states the circularity and this is the seam it lands on: folding the id
//! into a unit as a literal would change that unit's bytes, hence its content
//! hash, hence the id just folded. So the answer arrives from the outside.
//! `nvs_config::cache::program_id` combines every unit's content hash in
//! program order with the environment digest where both are in hand, the host
//! writes the result onto the context with
//! [`nvs_runtime::Ctx::set_program_id`] before any Novis code runs, and
//! [`nvs_core_program_id`] hands that string back and hashes nothing. The
//! member is therefore constant within a run by construction rather than by
//! memoization, and the 64 characters it returns are all 32 bytes: a caller
//! wanting eight can take eight, and one handed eight cannot get the rest.

use nvs_runtime::{Fault, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreField, CoreMethod, CoreOption, CoreProperty, CoreTy, ErrorDoc,
    MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// This class's fully-qualified name, in one place so the registry row and
/// every consumer that matches on it cannot drift apart.
pub(crate) const NAME: &str = "Core\\Program";

/// `T` — the interface or class the enumeration is asked for, written at the
/// call site.
/// [`CoreTy::Written`] owns why a variable appearing in no parameter position
/// has to be supplied there.
const T: CoreTy = CoreTy::Written("T");

/// The registry row. See [`crate::registry::CLASSES`].
///
/// The second row after `Core\Attributes` whose members never
/// run: `rule:programs/classes` answers `classes<T>()` while checking, so
/// [`crate::program`] registers a signature and an aborting body.
// rank: 560
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&PROGRAM_CARD),
    methods: &[
        CoreMethod {
            name: "classes",
            names: &[],
            params: &[CoreTy::Options(&QUERY)],
            defaults: &[],
            return_ty: CoreTy::Array(&FOUND),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_program_classes",
            doc: Some(&CLASSES_DOC),
        },
        CoreMethod {
            name: "id",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_program_id",
            doc: Some(&ID_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Program\FoundClass`'s fully-qualified name — `rule:programs/classes`'
/// row class.
pub const FOUND_CLASS_NAME: &str = r"Core\Program\FoundClass";

/// The immortal `Core\Program\FoundClass` row of the class `class`, whose full
/// name is `name`: the row a class query without `withAttribute` lists
/// (`rule:programs/classes`). `nvs-codegen` builds one per listed class per
/// distinct query when it links the unit's constant arrays.
///
/// Its slots are [`FOUND_CLASS`]'s: the name as an immortal string, `matches`
/// as `null`, which no program reads on such a row (`E1028`), and the class's
/// descriptor, which `create()` reads.
///
/// **What it spends:** one instance and one string, for the unit's lifetime.
///
/// # Safety
///
/// `class` must be a descriptor that outlives the row: one of the unit's own,
/// which the unit's table owns, or a `Core` class's, which lives for the
/// process.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the caller vouches for the descriptor's lifetime, and the row is \
              written into its own arena"
)]
pub unsafe fn found_row(
    class: *const nvs_runtime::ClassDesc,
    name: &str,
) -> std::sync::Arc<nvs_runtime::descriptions::ImmortalRow> {
    let mut arena = nvs_runtime::descriptions::ImmortalArena::new();
    let name = arena.string(name);
    // SAFETY: the caller guarantees that `class` outlives the row.
    let class = unsafe { Value::class_desc(class) };
    let row = crate::instance::immortal(&mut arena, &FOUND_CLASS, [name, Value::null(), class]);
    // SAFETY: `immortal` wrote the row into `arena`, and its class is a `Core`
    // descriptor, which lives for the process.
    std::sync::Arc::new(unsafe { nvs_runtime::descriptions::ImmortalRow::new(arena, row) })
}

/// `classes<T, C>`'s `C`: a `callable(...)` type returning `T`, and
/// `callable(): T` where the call writes none.
const QUERY_C: CoreTy = CoreTy::WrittenReturning("C", &T);

/// One row of `classes`' answer: `FoundClass<T, C, A>`. `A` is the attribute
/// declaration `withAttribute` names, which no type argument writes, so the
/// row spells it `mixed` for the card and `nvs_types::program` builds the
/// real type from the call.
const FOUND: CoreTy = CoreTy::InstanceAt(FOUND_CLASS_NAME, &[T, QUERY_C, CoreTy::Mixed]);

/// The text filters' type. Nullable so an omitted filter passes
/// [`Const::NeverWritten`], but the call is answered while compiling and no
/// filter value ever reaches a helper: `nvs_types::program` reads each one
/// as a literal from the call site.
const FILTER: CoreTy = CoreTy::Nullable(&CoreTy::Text(Qual::Neutral));

/// `classes`' options bag: the five filters of `rule:programs/classes`, each
/// optional, all joined with AND.
const QUERY: [CoreOption; 5] = [
    CoreOption {
        name: "hasMethod",
        ty: FILTER,
        default: Const::NeverWritten,
    },
    CoreOption {
        name: "declares",
        ty: FILTER,
        default: Const::NeverWritten,
    },
    CoreOption {
        name: "withAttribute",
        ty: FILTER,
        default: Const::NeverWritten,
    },
    CoreOption {
        name: "inNamespace",
        ty: FILTER,
        default: Const::NeverWritten,
    },
    CoreOption {
        name: "alsoIs",
        ty: CoreTy::Nullable(&CoreTy::Array(&CoreTy::Text(Qual::Neutral))),
        default: Const::NeverWritten,
    },
];

/// One entry of a row's `matches`: one place the attribute `A` is written.
const MATCH: CoreTy = CoreTy::Shape(&[&[
    CoreField {
        name: "member",
        ty: CoreTy::Text(Qual::Neutral),
        default: None,
    },
    CoreField {
        name: "target",
        ty: CoreTy::Text(Qual::Neutral),
        default: None,
    },
    CoreField {
        name: "attribute",
        ty: CoreTy::Var("A"),
        default: None,
    },
]]);

/// The row class of `classes`: one listed class, read through two read-only
/// properties and `create`. A program cannot make one; it receives it from
/// `classes`, whose answer `nvs_types::program` builds, so its members are
/// signatures with aborting bodies until `rule:programs/classes`' lowering
/// lands.
// rank: 565
pub(crate) const FOUND_CLASS: CoreClass = CoreClass {
    properties: &[
        CoreProperty {
            name: "name",
            ty: CoreTy::Text(Qual::Neutral),
            desc: "The full name of the class, such as `App\\Admin\\Page`.",
        },
        CoreProperty {
            name: "matches",
            ty: CoreTy::Array(&MATCH),
            desc: "One entry for each place the attribute of `withAttribute` is written on the \
                   class. `target` is `'class'`, `'method'` or `'property'`. `member` is the name \
                   of the method or property, and `''` for the class. Only a query with \
                   `withAttribute` has this property.",
        },
    ],
    name: FOUND_CLASS_NAME,
    doc: Some(&FOUND_CLASS_CARD),
    methods: &[],
    instance: &[CoreMethod {
        name: "create",
        names: &["arguments"],
        params: &[CoreTy::Variadic(&CoreTy::Mixed)],
        defaults: &[],
        return_ty: CoreTy::Var("T"),
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_program_found_class_create",
        doc: Some(&CREATE_DOC),
    }],
    slots: &["name", "matches", "class"],
    constants: &[],
};

/// `Core\Program::classes`' reference card — `rule:core-api/reference-card`.
const CLASSES_DOC: MethodDoc = MethodDoc {
    short: "Returns every class of the program that matches a query. The first type argument \
            `T` is an interface or a class: `Core\\Program::classes<Plugin>()` lists only the \
            classes that are a `Plugin`. The optional second type argument `C` is the type of \
            `create`, such as `callable(Db): Plugin`. Each filter is optional, and a class must \
            match all of them. Each filter value must be written in the call. Novis finds the \
            classes when it compiles the program, so nothing is searched while it runs.",
    params: &[
        ParamDoc {
            name: "hasMethod",
            desc: "The class has a method of this name. An inherited method counts.",
            shape: &[],
        },
        ParamDoc {
            name: "declares",
            desc: "The class itself declares a method of this name. An inherited method does \
                   not count.",
            shape: &[],
        },
        ParamDoc {
            name: "withAttribute",
            desc: "The attribute `X::class` is written on the class, on one of its methods or on \
                   one of its properties. Each row then has `matches`.",
            shape: &[],
        },
        ParamDoc {
            name: "inNamespace",
            desc: "The full class name starts with this namespace. `App\\Admin` lists \
                   `App\\Admin\\Page` but not `App\\AdminTools\\Page`.",
            shape: &[],
        },
        ParamDoc {
            name: "alsoIs",
            desc: "An array of `X::class`. The class must also be each of these interfaces or \
                   classes.",
            shape: &[],
        },
    ],
    ret: "An array with one row for each class, sorted by full class name. A row is a \
          `Core\\Program\\FoundClass` object. Abstract classes are not included. The array is \
          empty when no class matches.",
    errors: &[],
};

/// `Core\Program\FoundClass`'s class card — `rule:core-api/reference-card`.
const FOUND_CLASS_CARD: ClassDoc = ClassDoc {
    short: "One class that `Core\\Program::classes` found. `name` is the full class name, and \
            `create` creates a new object of the class.",
};

/// `Core\Program\FoundClass::create`'s reference card — `rule:core-api/reference-card`.
const CREATE_DOC: MethodDoc = MethodDoc {
    short: "Creates a new object of the row's class. The second type argument of the query is \
            the type of `create`: `Core\\Program::classes<Tab, callable(Db): Tab>()` gives \
            `$class->create($db)`. Without a second type argument, `create` takes no arguments.",
    params: &[ParamDoc {
        name: "arguments",
        desc: "The arguments for the constructor, in the order the second type argument \
               names them.",
        shape: &[],
    }],
    ret: "A new object of the class. Its type is the first type argument of the query. A \
          class whose constructor does not accept these arguments does not compile.",
    errors: &[],
};

/// `Core\Program`'s class card — `rule:core-api/reference-card`.
const PROGRAM_CARD: ClassDoc = ClassDoc {
    short: "Information about the whole program. `classes` returns every class that matches a \
            query, and each result can create a new object of its class. Novis finds these \
            classes when it compiles the program, so nothing is searched while it runs. `id` \
            returns a text that identifies this version of the program.",
};

/// `Core\Program::id`'s reference card — `rule:core-api/reference-card`.
const ID_DOC: MethodDoc = MethodDoc {
    short: "Returns a text that identifies this version of the program. It is a `BLAKE3` hash of \
            all the compiled code and of the environment it was compiled for. The same code on \
            the same server gives the same value on every run.",
    params: &[],
    ret: "64 lowercase hexadecimal characters. The value changes when the code or the environment \
          changes. It is safe to print, because a hash does not show any source code.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The program was started without an identity. `nvs run` always gives a program \
               one, so this happens only when a program is started some other way.",
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_program_classes" | "nvs_core_program_found_class_create" => {
            nvs_runtime::Borrowed::new((expanded_at_compile_time as *const ()).cast(), 0)
        }
        "nvs_core_program_id" => nvs_core_program_id::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Program::id(): string` — `rule:programs/program-id`'s identity, read back off the
    /// context the host wrote it onto.
    ///
    /// Every interesting decision is upstream of here, in the module doc: the
    /// formula is `nvs_config::cache::program_id`'s, the moment is program
    /// resolution, and this body neither hashes nor caches nor shortens
    /// anything. What it does decide is the empty case. A context nobody wrote
    /// an id onto throws rather than answering `""`, which is the call
    /// `Core\Command::completions` makes for a context with no program name and
    /// for the same reason: the value's whole use is as a key, and a key that
    /// silently collides across every such context is worse than a refusal that
    /// names what is missing.
    fn nvs_core_program_id(ctx, _args: [0]) {
        let id = ctx.program_id().to_owned();
        if id.is_empty() {
            // No case can reach this. `nvs run`, a served request, a spawned
            // script and every context `nvs test` starts write the id onto the
            // context before the program starts. Only a `Ctx` an embedder
            // builds by hand has none, and the `#[test]`
            // `id_refuses_a_context_no_host_wrote_an_identity_onto` asserts
            // the throw over one.
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "`Core\\Program::id` has no identity to answer with: no host wrote one onto this \
                 context before the program started"
                    .to_owned(),
            ));
        }
        Ok(Value::text(&id))
    }
}

/// The body the row names, and the one this crate hopes is never entered:
/// `rule:programs/classes` answers the query in `nvs check`, so a call reaching a helper
/// means `nvs-ir` lowered one it should have replaced.
extern "C" fn expanded_at_compile_time() {
    // Written through the handle rather than with `eprintln!`, which this
    // crate's lints refuse — and this is not a `Core` member's output anyway,
    // it is the last thing a process does before aborting.
    use std::io::Write as _;
    let _ = std::io::stderr().write_all(
        b"nvs: a `Core\\Program` class query reached a runtime helper - `rule:programs/classes` \
          answers `classes` and `create` in `nvs check`, so this is a bug in `nvs-ir`'s lowering \
          rather than in the program\n",
    );
    std::process::abort();
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, OutputSink, call};

    /// `rule:programs/classes` replaced three enumeration members with one query. What
    /// `Core\Program` registers is that query and the identity, and nothing else: an
    /// `implementing`, `implementingWith` or `constructors` row back in the list would be a
    /// second way to list classes.
    // covers: Core\Program::classes
    #[test]
    fn core_program_has_one_class_query_and_no_other_enumeration_member() {
        let names: Vec<&str> = super::CLASS.methods.iter().map(|m| m.name).collect();
        assert_eq!(names, ["classes", "id"], "Core\\Program's members");
        for symbol in [
            "nvs_core_program_implementing",
            "nvs_core_program_implementing_with",
            "nvs_core_program_constructors",
        ] {
            assert!(
                super::address(symbol).is_none(),
                "{symbol} still has an address"
            );
        }
        assert!(super::address("nvs_core_program_classes").is_some());
    }

    /// The one path in this module the `.nvst` corpus cannot reach, and the
    /// reason it cannot is the feature working: a `nvs run` writes the identity
    /// onto the context before the program starts, so a case would have to be
    /// run by a host that forgot to. `Ctx::new` is that host.
    ///
    /// What is asserted is the refusal *and* its sentence, because the sentence
    /// is the whole value of refusing: a member that answered `""` here would
    /// hand every such context the same cache key.
    // covers: Core\Program::id
    #[test]
    fn id_refuses_a_context_no_host_wrote_an_identity_onto() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        assert!(
            ctx.program_id().is_empty(),
            "a context nobody wrote an identity onto is the fixture"
        );
        assert_eq!(
            call(super::nvs_core_program_id::HELPER, &mut ctx, &[])
                .expect_err("a context with no identity has nothing to answer with"),
            nvs_runtime::THROWN
        );
        assert_eq!(
            ctx.take_pending().as_deref(),
            Some(
                "`Core\\Program::id` has no identity to answer with: no host wrote one onto this \
                 context before the program started"
            ),
            "the sentence names what is missing rather than what was asked for"
        );
    }

    /// The other half, over the same fixture: an identity a host *did* write is
    /// handed back whole, byte for byte and with nothing removed. 64 characters
    /// go in and 64 come out — this module truncates nothing, which is the one
    /// thing `rule:programs/program-id` forbids it to do.
    // covers: Core\Program::id
    #[test]
    fn id_answers_the_identity_the_host_wrote_and_shortens_nothing() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let written = "0".repeat(32) + &"f".repeat(32);
        ctx.set_program_id(written.as_str().into());
        let answer = call(super::nvs_core_program_id::HELPER, &mut ctx, &[])
            .expect("a context carrying an identity answers it");
        assert_eq!(
            answer.as_str_bytes().expect("`id` answers text"),
            written.as_bytes(),
            "the member hands back what the host wrote, unshortened"
        );

        #[expect(
            unsafe_code,
            reason = "this test owns the one reference `id` answered with, and no \
                      callee has seen it"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(answer) });
    }
}
