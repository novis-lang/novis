//! `Core\Attributes` — `rule:attributes/a-retrieval-matches-the-declaration-it-names` and `rule:attributes/retrieval-folds-while-checking`'s structural retrieval, and the one `Core` class whose members never
//! run.
//!
//! Every other class in this crate registers a signature *and* an
//! implementation. This one registers a signature and nothing else, because
//! `rule:attributes/retrieval-folds-while-checking` says what the members do: a
//! declaration's attached-attribute list is fully static and every payload is
//! already a compile-time constant
//! (`rule:attributes/payload-is-a-compile-time-constant`), so `nvs check` **replaces the call with its answer** — a compiled-in
//! `null`, the matched payload object itself, or the array of them. There is no
//! lookup left for a helper to perform, and `nvs_types::attributes` is where
//! the answer is computed.
//!
//! The two symbols below therefore name a body that exists only so
//! [`crate::symbols`] can hand the JIT an address for every registered member
//! without a second rule about which rows are exempt. Reaching one is a
//! compiler bug — `nvs-ir` lowers the call to the folded constant, so no
//! `InstKind::CoreCall` naming either symbol is ever emitted — and the body
//! says so and aborts rather than answering plausibly.
//!
//! # Why `$member` is one optional parameter rather than two overloads
//!
//! `rule:attributes/a-retrieval-matches-the-declaration-it-names` writes each member twice, once with a `$member` name and once without.
//! The registry has no overloading and wants none: what the two spellings
//! differ in is *which* declaration is named, which is one argument's worth of
//! information. So the parameter is a single `string` defaulting to the empty
//! string, which is not a member name any declaration can have — `rule:core-api/identifier-casing`'s
//! casing rule needs at least one character — and so is the one value that can
//! mean "the target itself" without shadowing a real name.

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// This class's fully-qualified name, in one place so the registry row and
/// every consumer that matches on it cannot drift apart.
pub(crate) const NAME: &str = "Core\\Attributes";

/// `T` — the shape a retrieval is asked for, written at the call site.
/// [`CoreTy::Written`] owns why a variable appearing in no parameter position
/// has to be supplied there, which is `rule:attributes/call-site-type-argument`'s whole subject.
const T: CoreTy = CoreTy::Written("T");

/// `$member` — the optional declaration name both members take, carrying
/// `rule:security/unclassified-parameter-refuses-tainted`
/// 's classification.
///
/// [`Qual::Neutral`] by the first bullet of [`Qual`]'s own rule, which is where
/// that rule is written: neither member's answer can carry a byte of either
/// argument. What comes back is a payload object read out of a *declaration*
/// — `rule:attributes/retrieval-folds-while-checking` folds the call to that
/// constant before anything runs — so the name
/// selects which declaration is read rather than flowing into what is read.
const MEMBER: CoreTy = CoreTy::Text(Qual::Neutral);

/// `Core\Attributes`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Reads the attributes written on a class, a method, a property or a parameter. You give \
            the shape you want, and the compiler finds the matching attribute. The call costs \
            nothing when the program runs.",
};

/// The registry row. See [`crate::registry::CLASSES`].
///
/// `rule:attributes/a-retrieval-matches-the-declaration-it-names` and `rule:attributes/retrieval-folds-while-checking`'s structural retrieval. Registered like any other class
/// and implemented by nothing — see [`crate::attributes`].
// rank: 30
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "get",
            names: &["target", "member"],
            params: &[CoreTy::Callable, MEMBER],
            defaults: &[Const::Str("")],
            return_ty: CoreTy::Nullable(&T),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_attributes_get",
            doc: Some(&GET_DOC),
        },
        CoreMethod {
            name: "all",
            names: &["target", "member"],
            params: &[CoreTy::Callable, MEMBER],
            defaults: &[Const::Str("")],
            return_ty: CoreTy::Array(&T),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_attributes_all",
            doc: Some(&ALL_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `$target`, documented once — both members take the same one.
const TARGET_DOC: ParamDoc = ParamDoc {
    name: "target",
    desc: "The method whose attributes are read, as its name without a call, such as \
           `User::save`. `User::constructor` reads the attributes of the class `User`.",
    shape: &[],
};

/// See [`TARGET_DOC`].
const MEMBER_DOC: ParamDoc = ParamDoc {
    name: "member",
    desc: "The name of a parameter of the method `$target`. When `$target` is a \
                   constructor, such as `User::constructor`, it can also be the name of a property \
                   of the class. The attributes of that parameter or property are read instead of \
                   the attributes of `$target`. Write it as a string literal. With any other \
           expression, such as a variable, no attribute matches. The default is the empty \
           string, which reads `$target` itself.",
    shape: &[],
};

/// `Core\Attributes::get`'s reference card — `rule:core-api/reference-card`.
const GET_DOC: MethodDoc = MethodDoc {
    short: "Returns the one attribute `T` of `$target`, or of its property or parameter `$member`. \
            `T` is the name of an attribute, such as `Cache` for `#[Cache(seconds: 300)]`. Novis \
            finds the attribute while it compiles the program, so the call costs nothing at run \
            time.",
    params: &[TARGET_DOC, MEMBER_DOC],
    ret: "An object with the fields of the attribute, such as `seconds`. The result is `null` when \
          there is no attribute `T`. When there is more than one, the code does not compile. Use \
          `all<T>` to get all of them. An attribute of another class is not in the result, \
                   also when it has the same fields.",
    errors: &[],
};

/// `Core\Attributes::all`'s reference card — `rule:core-api/reference-card`.
const ALL_DOC: MethodDoc = MethodDoc {
    short: "Returns every attribute `T` of `$target`, or of its property or parameter `$member`. \
            `T` is the name of an attribute, such as `Tag` for `#[Tag(name: 'users')]`. Novis finds \
            the attributes while it compiles the program, so the call costs nothing at run time.",
    params: &[TARGET_DOC, MEMBER_DOC],
    ret: "An array with one object for each attribute, in the order they are written. Each object \
          has the fields of the attribute, such as `name`. The array is empty when there is no \
          attribute `T`. An attribute of another class is not in the result, also when it \
                   has the same fields.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_attributes_get" | "nvs_core_attributes_all" => {
            nvs_runtime::Borrowed::new((folded_at_compile_time as *const ()).cast(), 0)
        }
        _ => return None,
    }))
}

/// The body both rows name, and the one this crate hopes is never entered:
/// `rule:attributes/retrieval-folds-while-checking` resolves a retrieval in `nvs check`, so a call reaching a
/// helper means `nvs-ir` lowered one it should have replaced.
extern "C" fn folded_at_compile_time() {
    // Written through the handle rather than with `eprintln!`, which this
    // crate's lints refuse: a `Core` member's own output goes through
    // `nvs_runtime::Ctx`'s sinks, and this is not output — it is the last
    // thing a process does before aborting.
    use std::io::Write as _;
    let _ = std::io::stderr().write_all(
        b"nvs: a `Core\\Attributes` retrieval reached a runtime helper - `rule:attributes/inert-metadata` \xc2\xa7 5 \
          folds every one of them in `nvs check`, so this is a bug in `nvs-ir`'s lowering \
          rather than in the program\n",
    );
    std::process::abort();
}
