//! `rule:security/tainted-qualifier`'s `tainted` and `rule:security/secret-qualifier`'s `secret`: one representation, two
//! independent axes, and the sinks that refuse them.
//!
//! The two are implemented together because they share one representation
//! ([`Ty::TaintedString`]/[`Ty::SecretString`]/[`Ty::SecretTaintedString`]/
//! etc. — one atom per combination) and one set of helpers
//! ([`is_tainted`]/[`is_secret`]/[`qualifiable_base`]/[`qualified_scalar`]).
//! Concatenation and interpolation poison their result on each axis
//! independently, exactly like `rule:types/declaration`'s `mixed`-arithmetic precedent.
//! [`apply_qualifier_conversion_rule`] is the conversion half: a checked
//! conversion to `uint`/`int`/`float`/`bool`/an enum's backing type launders
//! `tainted`, since none of those targets carry it and the shape is proven.
//! A `secret` operand does not convert to such a target at all
//! ([`reject_secret_conversion_loss`], `rule:security/secret-propagation`),
//! because a shape proof says nothing about confidentiality. `bytes`/`string`
//! (including the
//! identity-shaped `tainted string as string`/`secret string as string`, which
//! would otherwise be a silent bypass) keep both qualifiers across either
//! direction, per `rule:types/conversion`.
//!
//! **Text out of `mixed` is `tainted`** (`rule:security/taint-propagation`):
//! `mixed` is where request input lands and it carries no qualifier, so every
//! way text leaves it adds the bit — a conversion through
//! [`apply_qualifier_conversion_rule`], a `.` or an interpolation with a
//! `mixed` operand, an `is` that narrows one
//! ([`crate::expr::type_test`]). Where the text would land in a type the
//! program *wrote* — a shape's field, a `foreach` binding — the bit is not
//! added behind the declaration's back: [`reject_untainted_text_from_unchecked`]
//! asks for `tainted` to be written instead. In [`super::assign`]'s relation a same-base
//! value widens freely on either bit — a trusted, non-secret value is always a
//! safe over-approximation of "may be tainted"/"may be secret," the same
//! direction `mixed` never gets — but never narrows through assignment.
//!
//! **Clean is the proof, and tainted is the default.** [`text_class`] gives
//! every [`Ty`] variant a [`TextClass`] with no catch-all arm, and each walk
//! that asks whether text may come from outside — [`carries_tainted`],
//! [`carries_qualifier`], [`keys_from_outside`], `walks_outside_text`,
//! `field_from_outside` and `crate::derive`'s `classes_reached` and
//! `unqualified_text` — answers a type it does not name from it, in its own
//! direction. A `Core` class no registry row declares is tainted.
//! [`carries_tainted`] does not step into a shape's fields, as before: a
//! contagious member puts a shape argument's text in its result only where its
//! row says so. The walks
//! that ask another question of a type keep their own last arm: whether it is
//! `mixed` ([`carries_unchecked`]), an array, or a value with fields, and the
//! transforms ([`tainted_result`], [`untainted`]), which leave a type with no
//! `tainted` form as it is, so a contagious member that returns one refuses a
//! `tainted` argument.
//!
//! The sinks reachable here are eleven, and the three below are the ones a
//! conversion reaches. [`reject_computed_markup_conversion`]
//! is `rule:core-classes/html-auto-escape`'s compile-time half: `as Core\Html\Markup` accepts only a
//! literal string token, `tainted` or not. The rest of that rule is not a
//! conversion's, and `Core\Html` carries it.
//! [`reject_secret_markup_conversion`] is `rule:security/secret-sinks-refuse`'s sibling, giving a
//! `secret` operand there its own specific diagnostic ahead of the generic one
//! (escaping doesn't restore confidentiality, so `secret` gets no auto-escape
//! carve-out even once one exists for `tainted`). And
//! [`reject_secret_throwable_message`] is a `Throwable`-shaped class's
//! constructor message argument — see [`is_throwable_shaped`] for how that is
//! decided without a declared `Throwable`/`Exception`/`Error` stdlib to check
//! against.
//!
//! The next seven are read off a written argument rather than off a
//! conversion, because the member they reach declares an open type and the
//! call site is the last place the qualifier is visible:
//! [`reject_secret_debug_argument`], [`reject_secret_attribute_constant`],
//! [`reject_secret_boundary_argument`] — `rule:security/secret-sinks-refuse`'s `serialize()`-and-
//! `spawn` bullet, which is one check for both of `rule:classes/graph-copy`'s carriers —
//! [`reject_secret_published_argument`], which is `rule:core-classes/topic`'s bus reaching
//! that same graph copy through a third carrier,
//! [`reject_secret_cached_argument`], which is `Core\Cache\Store::put` reaching
//! it through a fourth, [`reject_secret_session_argument`], which is
//! `Core\Session::setShortLived` and `setLongLived` reaching it through the record a request writes back —
//! those two being the refusals that name a member taking the secret rather
//! than a reveal — [`reject_secret_encoded_argument`],
//! [`reject_secret_enqueued_argument`], which is that same encoder reached
//! through `Core\Queue::push` rather than written at the call, and
//! [`reject_secret_logged_argument`], whose open type is `array<mixed>` **by
//! design** rather than pending. A payload with one credential among public
//! fields is where the qualifier is in practice, so an array literal written
//! as an argument keeps a `secret` element on its own type
//! ([`check_array_literal`]), and each
//! of these reads it there.
//!
//! The last has no member behind it at all: [`reject_secret_output`] is
//! `rule:security/secret-sinks-refuse`'s terminal-output bullet, asked at `echo`
//! and `print`, where the operand is a statement's rather than a call's — and
//! where the qualifier
//! has usually arrived by the spreading described above rather than being
//! written on the operand itself.
//!
//! [`reject_secret_into_container`] is deliberately not counted among those
//! sinks: a sink refuses a value about to be *disclosed*, and this refuses one
//! about to be *stored* where the qualifier stops being visible —
//! `rule:security/secret-qualifier`'s container axis, asked at an array
//! element and at a shape field, with [`reject_secret_element_write`] the same
//! question at `$a["k"] = $secret`. It is the one refusal here that an
//! argument list steps past, because the three positions
//! `rule:security/secret-sinks-refuse` leaves open are all written as one.
//!
//! Part of [`super`]'s one expression checker, split across this directory so
//! a session editing one rule does not carry the rest in context. Every item
//! moved here unchanged; an item is `pub(crate)` where it reaches across these
//! modules, which is the reach it had when `expr` was a single file.

use super::*;
use nvs_stdlib::registry::Qual;

/// A position where a value's type is erased or derived again, so a
/// qualifier on it could be lost (`rule:testing/redeclaration-matrix`'s
/// qualifier table). Each variant names the check that keeps `secret` and
/// `tainted` there. A check that serves several positions takes the position
/// as an argument ([`check_key_qualifier`], and
/// [`reject_qualified_untyped_value`] through [`UntypedTarget::position`]).
///
/// `bun nv soundness` writes a `secret` cell and a `tainted` cell for each
/// variant to `tests/conformance/soundness/qualifier-<name>.errors.nvst`, and
/// the lib test `every_position_that_erases_a_type_has_its_soundness_cells`
/// fails on a variant with a missing cell. So a new position is a new variant,
/// and the matrix asks for its cells.
///
/// `pub` because the integration test
/// `the_form_each_refusal_names_compiles_at_every_erasing_position`
/// (`tests/qualifiers_hold.rs`) matches every variant, so a new position
/// fails to compile there until its typed form is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErasingPosition {
    /// `$x is T` narrows to `T` with the subject's qualifiers put back
    /// ([`super::type_test::keep_subject_qualifiers`]).
    TypeTest,
    /// `$x as T` keeps both qualifiers where `T` can carry them, and a
    /// `secret` operand does not convert to a type that cannot
    /// ([`apply_qualifier_conversion_rule`], [`reject_secret_conversion_loss`]).
    Conversion,
    /// A value placed in `mixed`: `secret` enters only `secret mixed`, and
    /// text out of `mixed` is `tainted` (`super::assign`'s relation).
    Widening,
    /// An argument of a call with no static parameter list: a bare
    /// `callable`, `$fn->call(...)`, a `mixed` receiver or a spread.
    UntypedCall,
    /// A property write through `mixed`, `object` or a shape that does not
    /// list the name.
    ErasedWrite,
    /// A read that loses the declared type of a property: a shape conversion
    /// over a class, and a read through `mixed`.
    ErasedRead,
    /// A value used as an array key: a subscript write, a compound write and
    /// a literal's key.
    Key,
    /// A `Core` member that makes keys from values
    /// ([`nvs_stdlib::registry::ParamText::Keys`]).
    KeyMakingMember,
    /// A `Core\Reflect` member that picks code by name, or hands a value to
    /// code it picked by name.
    Reflection,
    /// A `Core` member's type variable bound to a qualified type, such as
    /// `Core\Arr::first` over `array<secret string>`. The substitution keeps
    /// the argument's type whole, so the qualifier reaches the result, and no
    /// check of its own runs there. The matrix's cells are its proof.
    GenericInstantiation,
}

impl ErasingPosition {
    /// Every position, in the order the matrix writes them.
    pub const ALL: [Self; 10] = [
        Self::TypeTest,
        Self::Conversion,
        Self::Widening,
        Self::UntypedCall,
        Self::ErasedWrite,
        Self::ErasedRead,
        Self::Key,
        Self::KeyMakingMember,
        Self::Reflection,
        Self::GenericInstantiation,
    ];

    /// The name `bun nv soundness` writes in the cell's file name and comment.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TypeTest => "type-test",
            Self::Conversion => "conversion",
            Self::Widening => "widening",
            Self::UntypedCall => "untyped-call",
            Self::ErasedWrite => "erased-write",
            Self::ErasedRead => "erased-read",
            Self::Key => "key",
            Self::KeyMakingMember => "key-making-member",
            Self::Reflection => "reflection",
            Self::GenericInstantiation => "generic-instantiation",
        }
    }
}

/// What a value of a type can carry as text, for every walk that asks whether
/// text may come from outside (`rule:security/taint-propagation`).
///
/// **Clean is the proof, and tainted is the default.** [`text_class`] names
/// every [`Ty`] variant with no catch-all arm, so a variant added later does
/// not compile until somebody decides its class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextClass {
    /// No text: a number, a `bool`, `null`, an enum, a callable, a `Core`
    /// instance whose text leaves only through its members, or the error type.
    NoText,
    /// Text the program made: a plain `string` or `bytes`, with or without
    /// `secret`, a literal's single-value type, a class or property name.
    Clean,
    /// Text that may come from outside: a `tainted` atom, `mixed`, `object`,
    /// `iterable`, a type variable, a source of request bytes, and a `Core`
    /// class that no registry row declares.
    Tainted,
    /// The text of these types, and nothing of its own: an array's element, a
    /// shape's fields, a union's or an intersection's members, and a class's
    /// type arguments. A program's own class also has its declared properties,
    /// which only a walk with the signature table reads, so a walk that reads
    /// them names [`Ty::Class`] itself.
    Holds(Vec<TypeId>),
}

/// The [`TextClass`] of `ty`. Each walk reads the answer in its own direction:
/// a walk that *sets* the bit counts [`TextClass::Tainted`] and steps into
/// [`TextClass::Holds`], and a walk that *admits* admits only
/// [`TextClass::Clean`] and [`TextClass::NoText`].
///
/// A `Core` class is [`TextClass::NoText`] only where
/// [`nvs_stdlib::registry::instance_carries_no_text`] says so. A source of
/// request bytes is [`TextClass::Tainted`], a class of cells holds its type
/// arguments, and a name no row declares is [`TextClass::Tainted`].
#[must_use]
pub fn text_class(ty: TypeId, interner: &TypeInterner) -> TextClass {
    match interner.get(ty) {
        Ty::Null
        | Ty::Bool
        | Ty::Int
        | Ty::Uint
        | Ty::Float
        | Ty::Decimal
        | Ty::True
        | Ty::False
        | Ty::SingleValueInt(_)
        | Ty::Enum(..)
        | Ty::EnumCase(..)
        | Ty::Void
        | Ty::Never
        | Ty::Callable
        | Ty::CallableSig { .. }
        | Ty::ShapeOfCallables(_)
        // `rule:types/one-mistake-reports-once`: a program with the error type
        // never runs, so its text reaches nothing.
        | Ty::Error => TextClass::NoText,
        Ty::String
        | Ty::Bytes
        | Ty::SecretString
        | Ty::SecretBytes
        | Ty::SingleValueString(_)
        | Ty::StringHoles { tainted: false, .. }
        | Ty::ClassRef(_)
        | Ty::PropertyKey(_)
        | Ty::PropertyPath(_) => TextClass::Clean,
        Ty::TaintedString
        | Ty::TaintedBytes
        | Ty::SecretTaintedString
        | Ty::SecretTaintedBytes
        | Ty::StringHoles { tainted: true, .. }
        | Ty::Mixed
        | Ty::SecretMixed
        | Ty::Object
        | Ty::Iterable
        | Ty::TypeVar(_) => TextClass::Tainted,
        Ty::Array(elem, _) => TextClass::Holds(vec![*elem]),
        Ty::Shape(fields) => TextClass::Holds(fields.iter().map(|field| field.ty).collect()),
        Ty::CoreShape(shape) => {
            TextClass::Holds(shape.fields.iter().map(|field| field.ty).collect())
        }
        Ty::Union(members) | Ty::Intersection(members) => TextClass::Holds(members.to_vec()),
        Ty::Class(qname, args) if qname.is_core() => {
            let name = qname.as_str();
            if nvs_stdlib::registry::carries_tainted_bytes(name)
                || nvs_stdlib::registry::renders_tainted_text(name)
            {
                TextClass::Tainted
            } else if nvs_stdlib::registry::holds_cells_of_its_source(name) {
                TextClass::Holds(args.to_vec())
            } else if nvs_stdlib::registry::instance_carries_no_text(name) {
                TextClass::NoText
            } else {
                TextClass::Tainted
            }
        }
        Ty::Class(_, args) => TextClass::Holds(args.to_vec()),
    }
}

/// Whether a value of `ty` can carry `tainted` text anywhere, read entirely
/// from [`text_class`] in the direction that sets the bit. `mixed` and its
/// family count here, as an encoder counts them (`rule:security/taint-propagation`).
///
/// `pub` for `tests/text_class.rs`, which holds the classifier to its answers.
#[must_use]
pub fn may_carry_outside_text(ty: TypeId, interner: &TypeInterner) -> bool {
    match text_class(ty, interner) {
        TextClass::Tainted => true,
        TextClass::Clean | TextClass::NoText => false,
        TextClass::Holds(children) => children
            .iter()
            .any(|&child| may_carry_outside_text(child, interner)),
    }
}

/// Whether `ty` carries `rule:security/tainted-qualifier`'s `tainted` qualifier — on its own
/// (`tainted string`/`tainted bytes`) or composed with `secret`
/// (`secret tainted string`/`secret tainted bytes`, `rule:security/secret-qualifier`). The one
/// question every taint propagation/laundering rule in this module reduces
/// to.
///
/// `pub` because `nvs_lsp::semantic` colours a use site with the qualifier its
/// value carries, and "what does this type carry" must have one answer for the
/// checker and the editor both.
#[must_use]
pub fn is_tainted(ty: TypeId, interner: &TypeInterner) -> bool {
    matches!(
        interner.get(ty),
        Ty::TaintedString
            | Ty::TaintedBytes
            | Ty::SecretTaintedString
            | Ty::SecretTaintedBytes
            | Ty::StringHoles { tainted: true, .. }
    )
}

/// Whether `ty` carries `tainted` **anywhere it could be carried** — the atom
/// itself, an array's element, or any member of a union.
///
/// [`is_tainted`] asks about one atom, which is the right question for a
/// conversion, an operator and an assignment, because each of those already
/// walks a composite structurally. An *argument* is the one position where it
/// is the wrong question: `rule:security/unclassified-parameter-refuses-tainted`'s admission hands a whole argument to
/// [`untainted`], so the contagion that admission implies has to be read with
/// the same reach [`untainted`] and [`tainted_result`] have. A
/// [`Qual::Contagious`] parameter handed a `string|tainted string` — which is
/// what `$name ?? "default"` over a `?tainted string` is, and so what every
/// environment read arrives as — would otherwise be admitted on one rule and
/// found untainted on the other, and the call would launder for free.
///
/// It reaches one shape further than [`untainted`] does, through `array<…>` as
/// well, and the asymmetry is the point: this answer decides whether to *set*
/// the bit on a result, where reaching too far only over-taints, while
/// [`untainted`]'s decides whether to *admit*, where reaching too far is a
/// leak. So the safe direction is the wide one here and the narrow one there.
///
/// **A source of request bytes carries it too**
/// (`rule:core-api/a-member-takes-the-source-the-program-holds`): an
/// `Iterable<T>` or `Iterator<T>` whose `T` carries it, and an instance of a
/// `Core` class that [`nvs_stdlib::registry::carries_tainted_bytes`] names, such as
/// `Core\Request\Part`. A member that reads a part's bytes into its result
/// would otherwise give plain text for an upload, because the class has no
/// qualifier to read. A `Core\IO\File` carries nothing.
pub(crate) fn carries_tainted(ty: TypeId, interner: &TypeInterner) -> bool {
    if is_tainted(ty, interner) {
        return true;
    }
    match interner.get(ty) {
        // Text out of `mixed` is [`carries_unchecked`]'s question, and each
        // caller asks it beside this one.
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable | Ty::TypeVar(_) => false,
        // A shape's fields are not this walk's reach. A contagious argument
        // that is a shape, such as an extension's plan, puts its fields in the
        // result only where the member writes them there, and its row says so.
        Ty::Shape(_) | Ty::CoreShape(_) | Ty::Intersection(_) => false,
        // The keys of an `array<tainted string, T>` are outside text of their
        // own, which an encoder or a conversion of the array carries on.
        Ty::Array(_, Some(key)) if interner.is_outside_key(*key) => true,
        // `rule:iteration/keyed-interfaces`' pair and the iteration
        // interfaces carry it through their type arguments, which
        // [`text_class`] gives as what they hold.
        _ => match text_class(ty, interner) {
            TextClass::Tainted => true,
            TextClass::Clean | TextClass::NoText => false,
            TextClass::Holds(children) => children
                .iter()
                .any(|&child| carries_tainted(child, interner)),
        },
    }
}

/// Whether `ty` carries `secret` anywhere it could be carried — the atom
/// itself, an array's element, or any member of a union.
///
/// [`carries_tainted`]'s twin one axis over, and read for its reason: a `.`,
/// an interpolation or an `as` conversion over a `?secret string` or a
/// `secret string|int` sets the bit on its result. The answer decides whether
/// to *set* the bit, so reaching too far only refuses at a sink.
pub(crate) fn carries_secret(ty: TypeId, interner: &TypeInterner) -> bool {
    if is_secret(ty, interner) {
        return true;
    }
    match interner.get(ty) {
        Ty::Array(elem, _) => carries_secret(*elem, interner),
        Ty::Union(members) => members
            .iter()
            .any(|&member| carries_secret(member, interner)),
        _ => false,
    }
}

/// Whether text taken out of a value of type `ty` comes from `mixed` — the
/// atom itself, an array's element, or any member of a union. Such text is
/// `tainted` whatever it is converted, concatenated or narrowed to
/// (`rule:security/taint-propagation`), because `mixed` is where request input
/// lands and the qualifier cannot be written on it
/// (`rule:security/tainted-qualifier`).
///
/// A plain `object` and an `iterable` are unchecked too. Neither names what is
/// in it, so `$o as string` over a `Core\Ldap\Filter` built from a request and
/// `$i as array<string>` over a decoded list are both outside text.
///
/// It reaches as far as [`carries_tainted`] does and for its reason: the
/// answer decides whether to *set* the bit, so reaching too far over-taints
/// and never leaks.
///
/// A type variable is unchecked too. It is the type of a value in the body of
/// an `extend` block on a generic `Core` class, which is compiled once for
/// every type argument, `tainted string` included.
///
/// The error type is not `mixed` here: a program that has it never runs, so
/// its text reaches nothing, and tainting it would report a second error at
/// every place it is used as a `string` (`rule:types/one-mistake-reports-once`).
pub(crate) fn carries_unchecked(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable | Ty::TypeVar(_) => true,
        Ty::Array(elem, _) => carries_unchecked(*elem, interner),
        Ty::Union(members) => members
            .iter()
            .any(|&member| carries_unchecked(member, interner)),
        _ => false,
    }
}

/// Whether a parameter or a position declared `ty` is `mixed` or one of its
/// family, itself, as an array's element or as a member of a union.
///
/// [`carries_unchecked`] without the type variable, for the two callers that
/// read a *declared* type: a `Core` row's own `T` is not `mixed` there.
pub(crate) fn declares_mixed(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable => true,
        Ty::Array(elem, _) => declares_mixed(*elem, interner),
        Ty::Union(members) => members
            .iter()
            .any(|&member| declares_mixed(member, interner)),
        _ => false,
    }
}

/// Whether a value of `ty` may be an array: an array, `mixed`, a type variable,
/// or a union with one of them among its members.
fn holds_array(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Array(..) | Ty::Mixed | Ty::SecretMixed | Ty::Iterable | Ty::TypeVar(_) => true,
        Ty::Union(members) => members.iter().any(|&member| holds_array(member, interner)),
        _ => false,
    }
}

/// [`carries_unchecked`] with every array arm left out: whether `ty` is
/// `mixed`, or a union with `mixed` itself among its members.
fn unchecked_outside_arrays(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable | Ty::TypeVar(_) => true,
        Ty::Union(members) => members
            .iter()
            .any(|&member| unchecked_outside_arrays(member, interner)),
        _ => false,
    }
}

/// [`carries_unchecked`], widened by plain `object` for the two places a
/// value's *fields* are read at a type the program names: a shape target of
/// `as` or `is`. An `object` names no class, so its fields are as untyped as
/// a `mixed`'s, and `$m as object` must not be a step around the rule.
pub(crate) fn fields_unchecked(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Object => true,
        Ty::Union(members) => members
            .iter()
            .any(|&member| fields_unchecked(member, interner)),
        _ => carries_unchecked(ty, interner),
    }
}

/// Whether the keys a `foreach` binds over a `subject` of type `ty` can come
/// from outside the program, so the key binding is `tainted string`
/// (`rule:security/taint-propagation`): a `mixed` or `iterable` subject, and
/// an array whose element type carries `tainted` or `mixed` anywhere.
///
/// An array's type records no qualifier on its keys, so the element type is
/// the evidence: `queryArray`'s `array<tainted string>`, `headers()`'s
/// `array<array<tainted string>>` and a decoded `array<mixed>` were all keyed
/// by the peer. An array the program filled with tainted values under its own
/// literal keys is tainted here too. That only over-taints, which is
/// [`carries_unchecked`]'s safe direction.
///
/// Where the elements have no text, as in an `array<int>`, they show nothing.
/// The key of the type says it there: `array<tainted string, int>`, which
/// [`outside_keys_kept`] and a `Core` member that copies keys write.
pub(crate) fn keys_from_outside(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        // The error type is not `mixed` here, for [`carries_unchecked`]'s reason.
        Ty::Mixed | Ty::SecretMixed | Ty::Iterable | Ty::TypeVar(_) => true,
        Ty::Array(elem, key) => {
            key.is_some_and(|key| interner.is_outside_key(key))
                || shows_outside_keys(*elem, interner)
                // An `array<V>` in the body of an `extend` block can be the
                // `array<tainted string>` of a call.
                || carries_unchecked(*elem, interner)
        }
        // A class's keys are outside text when [`text_class`] cannot prove
        // the class clean, such as a `Core` class no row declares.
        Ty::Class(..) => text_class(ty, interner) == TextClass::Tainted,
        // Any other value has no keys: a scalar, a shape, a callable.
        _ => false,
    }
}

/// Whether an array of `elem` reads its keys back tainted by its element type
/// alone, at every call: `elem` carries `tainted` or `mixed` anywhere.
///
/// A type variable shows nothing here. This answer lets a key from outside
/// into an array, and leaves the key out of the type, and the caller of an
/// `extend` block's method reads an `array<V>` as an `array<int>`.
/// [`keys_from_outside`] is the question for a key that is read.
pub(crate) fn shows_outside_keys(elem: TypeId, interner: &TypeInterner) -> bool {
    carries_tainted(elem, interner) || unchecked_at_every_call(elem, interner)
}

/// [`carries_unchecked`] with no type variable counted.
fn unchecked_at_every_call(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::TypeVar(_) => false,
        Ty::Array(elem, _) => unchecked_at_every_call(*elem, interner),
        Ty::Union(members) => members
            .iter()
            .any(|&member| unchecked_at_every_call(member, interner)),
        _ => carries_unchecked(ty, interner),
    }
}

/// Whether an array of type `ty` may take a key from outside: its keys read
/// back tainted at every call. Any other type is [`keys_from_outside`]'s
/// answer.
pub(crate) fn takes_outside_keys(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Array(elem, key) => {
            key.is_some_and(|key| interner.is_outside_key(key))
                || shows_outside_keys(*elem, interner)
        }
        _ => keys_from_outside(ty, interner),
    }
}

/// Whether `result`, the type of a member that copies the keys of `source`,
/// needs no mark for them: `source` is an `array<V>` whose keys only the type
/// variable `V` leaves open, and each array in `result` has elements of the
/// same type. Whatever a call puts in for `V`, the two say the same about
/// their keys.
pub(crate) fn result_shows_keys_of(
    source: TypeId,
    result: TypeId,
    interner: &TypeInterner,
) -> bool {
    fn contains(ty: TypeId, elem: TypeId, interner: &TypeInterner) -> bool {
        ty == elem
            || match interner.get(ty) {
                Ty::Array(inner, _) => contains(*inner, elem, interner),
                Ty::Union(members) => members
                    .iter()
                    .any(|&member| contains(member, elem, interner)),
                _ => false,
            }
    }
    fn shows(ty: TypeId, elem: TypeId, interner: &TypeInterner) -> bool {
        if ty == elem {
            return true;
        }
        match interner.get(ty) {
            Ty::Array(inner, _) => {
                contains(*inner, elem, interner) && shows(*inner, elem, interner)
            }
            Ty::Union(members) => members.iter().all(|&member| shows(member, elem, interner)),
            _ => true,
        }
    }
    match interner.get(source) {
        Ty::Array(elem, _) => {
            !takes_outside_keys(source, interner) && shows(result, *elem, interner)
        }
        _ => false,
    }
}

/// `to`, the target of an `as` or an `is` over a `from`, with
/// `array<tainted string, …>` for each array in it when the keys of `from` can
/// come from outside the program (`rule:security/taint-propagation`). The
/// conversion copies the keys and checks only the elements, so an
/// `array<int>` made from a decoded value still has the peer's keys.
///
/// The answer sets a mark, so reaching too far refuses and never leaks.
pub(crate) fn outside_keys_kept(from: TypeId, to: TypeId, interner: &mut TypeInterner) -> TypeId {
    if !holds_array(to, interner) || !has_outside_keys(from, interner) {
        return to;
    }
    let outside = interner.tainted_string();
    with_plain_keys_as(to, outside, interner)
}

/// Whether `ty`, or a member of the union it is, has keys from outside. A
/// plain `object` counts, because it names nothing of what is in it.
fn has_outside_keys(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Object => true,
        Ty::Union(members) => members
            .iter()
            .any(|&member| has_outside_keys(member, interner)),
        _ => keys_from_outside(ty, interner),
    }
}

/// `ty` with `key` as the key of each array with plain string keys: the array
/// itself, an array in its elements and a member of a union. An enum key
/// stays, because every key of that array is a case.
pub(crate) fn with_plain_keys_as(ty: TypeId, key: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(ty).clone() {
        Ty::Array(elem, held) => {
            let elem = with_plain_keys_as(elem, key, interner);
            interner.array_keyed(elem, held.or(Some(key)))
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| with_plain_keys_as(member, key, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The one check of a key's qualifier, asked at every position a value
/// becomes an array key: a subscript write and every compound write, a key
/// of an array literal whatever position the literal is in, and the values
/// or callback results of a `Core` member the registry marks as making keys
/// ([`nvs_stdlib::registry::Param::keys`]). Every write spelling reaches it
/// but `unset`, which adds no key.
///
/// An array's type records no qualifier on its keys, so `Core\Arr::keys`, a
/// `foreach`, a dump and an error message read a key back as plain text.
///
/// - **A key whose type contains `secret` is `E0896` in every array**
///   (`rule:security/secret-qualifier`). No element type changes how a key
///   is read back, so there is no array it may enter.
/// - **A `tainted` key is `E0401`** where `base` is an array whose keys
///   [`takes_outside_keys`] reads as the program's own
///   (`rule:security/taint-propagation`). The program writes the qualifier on
///   the element type, or checks the key, as
///   [`reject_untainted_text_from_unchecked`] asks of a shape. At a member
///   that makes keys, `base` is the call's answer.
/// - **A `mixed` key is refused there too**, because text out of `mixed` is
///   `tainted` ([`key_text_unchecked`]).
///
/// A type that is never a key has its own error where the key is written
/// ([`super::literals::check_array_key_type`]), so nothing is added there. An
/// `array<E, T>` takes only cases of `E`, and that check has reported every
/// other key.
///
/// Returns whether it reported, so a caller judging an element can report
/// one mistake once.
pub(crate) fn check_key_qualifier(
    key: Span,
    key_ty: TypeId,
    base: TypeId,
    position: ErasingPosition,
    env: &mut Env<'_>,
) -> bool {
    debug_assert!(matches!(
        position,
        ErasingPosition::Key | ErasingPosition::KeyMakingMember
    ));
    if position == ErasingPosition::Key
        && (super::literals::never_a_key(key_ty, env.interner)
            || env.interner.array_enum_key(base).is_some())
    {
        return false;
    }
    if contains_secret(key_ty, env.interner) {
        let found = env.interner.describe(key_ty);
        env.diags.report(
            Diagnostic::error(
                code::E_SECRET_ARRAY_KEY,
                format!("a `secret` value cannot be an array key, found `{found}`"),
            )
            .with_primary(key, "this key is `secret`")
            .with_help(
                "the keys of an array are read back as plain text, for example by \
                 `Core\\Arr::keys` and by `foreach`. Use a key that is not secret, and keep the \
                 secret in the element value",
            ),
        );
        return true;
    }
    let tainted = carries_tainted(key_ty, env.interner);
    if !(tainted || key_text_unchecked(key_ty, env.interner))
        || !matches!(env.interner.get(base), Ty::Array(..))
        || takes_outside_keys(base, env.interner)
    {
        return false;
    }
    let array = env.interner.describe(base);
    let (found, label) = if tainted {
        ("tainted string".to_owned(), "this key is `tainted`")
    } else {
        (
            env.interner.describe(key_ty),
            "this key can be text from outside the program",
        )
    };
    env.diags.report(
        Diagnostic::error(
            code::E_TYPE_MISMATCH,
            format!("expected a `string` key, found `{found}`: `{array}` has no tainted keys"),
        )
        .with_primary(key, label)
        .with_help(
            "the keys of this array are read back as plain `string`, so a key from outside cannot \
             be added. Give the array a type whose keys are tainted, such as \
             `array<tainted string, int>` or `array<tainted string>`, or check the key and pass \
             it through \
             `Core\\Taint::assertTrusted($key, \"reason\")`",
        ),
    );
    true
}

/// Whether a key of type `ty` can be text out of `mixed`: `mixed` itself, a
/// type variable, or a union with one of them. An `object`, an `iterable` and
/// an array are never a key, so [`carries_unchecked`] would refuse too much.
fn key_text_unchecked(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Mixed | Ty::SecretMixed | Ty::TypeVar(_) => true,
        Ty::Union(members) => members
            .iter()
            .any(|&member| key_text_unchecked(member, interner)),
        _ => false,
    }
}

/// Whether `ty` names a shape with a text field written without `tainted` —
/// at the top, inside an array's element, or as a union member. The shape's
/// own fields are read by [`crate::derive::unqualified_text`], the question a
/// decode site asks of the same spelling.
fn untainted_shape_text(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Shape(fields) => fields
            .iter()
            .any(|field| crate::derive::unqualified_text(field.ty, interner)),
        Ty::Array(elem, _) => untainted_shape_text(*elem, interner),
        Ty::Union(members) | Ty::Intersection(members) => members
            .iter()
            .any(|&member| untainted_shape_text(member, interner)),
        _ => false,
    }
}

/// `rule:security/taint-propagation`'s one refusal: text out of `mixed` is
/// `tainted`, and where it would land in a type the program wrote, the
/// program writes the qualifier. `target` is that type: a shape converted or
/// tested into from `from`. Returns whether it reported.
///
/// The bit is never added to a written shape for the program
/// (`rule:security/tainted-qualifier`): a declaration that understates the
/// value is the thing the qualifier exists to avoid. `as string` is not a
/// declaration, so [`apply_qualifier_conversion_rule`] adds the bit there.
pub(crate) fn reject_untainted_text_from_unchecked(
    from: TypeId,
    target: TypeId,
    span: Span,
    env: &mut Env<'_>,
) -> bool {
    let unchecked =
        fields_unchecked(from, env.interner) || untainted_field_from_outside(from, target, env);
    let shape = untainted_shape_text(target, env.interner);
    if !unchecked || !shape {
        return false;
    }
    let source = env.interner.describe(from);
    let written = env.interner.describe(target);
    env.diags.report(
        Diagnostic::error(
            code::E_UNCHECKED_TEXT_NOT_TAINTED,
            format!("`{written}` gets its text from `{source}`, so it must be `tainted {{…}}`"),
        )
        .with_primary(span, format!("this is `{written}`"))
        .with_help(
            "Text from a `mixed` value can come from outside the program, so it is tainted. \
             The same is true for an object field that is `mixed` or tainted. \
             Write `tainted` before the type, as in `tainted string` or `tainted { name: string }`. \
             Then check or escape the text before you use it in a query, a page or a command.",
        ),
    );
    true
}

/// Whether a value of type `ty` has fields a shape target reads: a class, a
/// shape, `object`, or a union with one of them. Over such a subject,
/// `is tainted {…}` is admitted, because [`untainted_field_from_outside`] can
/// ask for it there.
pub(crate) fn has_fields(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Class(..) | Ty::Shape(_) | Ty::Object => true,
        Ty::Union(members) => members.iter().any(|&member| has_fields(member, interner)),
        _ => false,
    }
}

/// Whether a text field of the shape `target`, written without `tainted`,
/// is filled from a field of `from` whose text is unchecked or `tainted`
/// (`rule:security/taint-propagation`). `from` is a class, a shape, or a
/// union of them; the field is the class's declared property of that name,
/// with the class's type arguments put in, or the shape's field.
///
/// A field `from` does not declare is read from a subclass at run time, and
/// its type is as unknown as an `object`'s, so it counts as unchecked. A
/// nested shape field is asked again one level down.
fn untainted_field_from_outside(from: TypeId, target: TypeId, env: &mut Env<'_>) -> bool {
    let fields = match env.interner.get(target) {
        Ty::Shape(fields) => fields.clone(),
        Ty::Union(members) => {
            let members = members.clone();
            return members
                .iter()
                .any(|&member| untainted_field_from_outside(from, member, env));
        }
        _ => return false,
    };
    fields.iter().any(|field| {
        crate::derive::unqualified_text(field.ty, env.interner)
            && field_from_outside(from, &field.name, field.ty, env)
    })
}

/// [`untainted_field_from_outside`] for one field `name` of `from`, which
/// fills a target field of type `wanted`.
fn field_from_outside(from: TypeId, name: &str, wanted: TypeId, env: &mut Env<'_>) -> bool {
    let source = match env.interner.get(from).clone() {
        Ty::Union(members) => {
            return members
                .iter()
                .any(|&member| field_from_outside(member, name, wanted, env));
        }
        Ty::Class(qname, args) => {
            let Some(declared) =
                crate::signatures::resolve_property(&qname, name, env.signatures, env.graph)
            else {
                return true;
            };
            crate::generics::with_class_args(&qname, &args, declared, env.interner)
        }
        Ty::Shape(fields) => match fields.iter().find(|field| field.name == name) {
            Some(field) => field.ty,
            None => return true,
        },
        // Any other value fills the field from what [`text_class`] says it
        // has: an element, a member, or text that may be outside.
        _ => {
            return match text_class(from, env.interner) {
                TextClass::Tainted => true,
                TextClass::Clean | TextClass::NoText => false,
                TextClass::Holds(children) => children
                    .iter()
                    .any(|&child| field_from_outside(child, name, wanted, env)),
            };
        }
    };
    fields_unchecked(source, env.interner)
        || carries_tainted(source, env.interner)
        || untainted_field_from_outside(source, wanted, env)
}

/// [`outside_keys_kept`] for the fields of each shape in `to`, the target of an
/// `as` or an `is` over a `from`: a field `array<int>` is
/// `array<tainted string, int>` when the keys of the value that fills it can
/// come from outside the program. The conversion checks the elements of that
/// array and never its keys.
///
/// The value that fills a field is the one [`field_from_outside`] reads: the
/// field of that name in a shape or a class. A name `from` does not declare is
/// as unknown as a field of an `object`, so its keys count as outside.
pub(crate) fn outside_keys_in_fields(from: TypeId, to: TypeId, env: &mut Env<'_>) -> TypeId {
    if fields_unchecked(from, env.interner) {
        return with_outside_keys_in_shapes(to, env.interner);
    }
    match env.interner.get(to).clone() {
        Ty::Shape(fields) => {
            let mut fields = fields.to_vec();
            for field in &mut fields {
                field.ty = field_keys_kept(from, &field.name, field.ty, env);
            }
            env.interner.shape(fields)
        }
        Ty::Array(elem, key) => {
            let elem = elements_of(from, env.interner)
                .into_iter()
                .fold(elem, |elem, source| {
                    outside_keys_in_fields(source, elem, env)
                });
            env.interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| outside_keys_in_fields(from, member, env))
                .collect();
            env.interner.make_union(members)
        }
        _ => to,
    }
}

/// The type `wanted` of the field `name` in a shape target, with the keys of
/// the value in `from` that fills it ([`outside_keys_in_fields`]).
fn field_keys_kept(from: TypeId, name: &str, wanted: TypeId, env: &mut Env<'_>) -> TypeId {
    let source = match env.interner.get(from).clone() {
        Ty::Union(members) | Ty::Intersection(members) => {
            return members.iter().fold(wanted, |wanted, &member| {
                field_keys_kept(member, name, wanted, env)
            });
        }
        Ty::Class(qname, args) => {
            crate::signatures::resolve_property(&qname, name, env.signatures, env.graph).map(
                |declared| crate::generics::with_class_args(&qname, &args, declared, env.interner),
            )
        }
        Ty::Shape(fields) => fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| field.ty),
        // No other value has fields: a scalar, an array, a callable.
        _ => return wanted,
    };
    let Some(source) = source else {
        let outside = env.interner.tainted_string();
        let wanted = with_plain_keys_as(wanted, outside, env.interner);
        return with_outside_keys_in_shapes(wanted, env.interner);
    };
    let wanted = outside_keys_kept(source, wanted, env.interner);
    outside_keys_in_fields(source, wanted, env)
}

/// `ty` with [`with_plain_keys_as`] and the key `tainted string` in each field
/// of each shape in it, at any depth.
fn with_outside_keys_in_shapes(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(ty).clone() {
        Ty::Shape(fields) => {
            let outside = interner.tainted_string();
            let mut fields = fields.to_vec();
            for field in &mut fields {
                let keyed = with_plain_keys_as(field.ty, outside, interner);
                field.ty = with_outside_keys_in_shapes(keyed, interner);
            }
            interner.shape(fields)
        }
        Ty::Array(elem, key) => {
            let elem = with_outside_keys_in_shapes(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| with_outside_keys_in_shapes(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The element type of each array `ty` can be.
fn elements_of(ty: TypeId, interner: &TypeInterner) -> Vec<TypeId> {
    match interner.get(ty) {
        Ty::Array(elem, _) => vec![*elem],
        Ty::Union(members) => members
            .iter()
            .flat_map(|&member| elements_of(member, interner))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether `ty` carries `rule:security/secret-qualifier`'s `secret` qualifier — on its own or
/// composed with `tainted`, or as `secret mixed`. The `secret`-axis counterpart of [`is_tainted`];
/// the two are independent bits, so a caller checking one never implies
/// anything about the other. `pub` for [`is_tainted`]'s reason.
#[must_use]
pub fn is_secret(ty: TypeId, interner: &TypeInterner) -> bool {
    matches!(
        interner.get(ty),
        Ty::SecretString
            | Ty::SecretBytes
            | Ty::SecretTaintedString
            | Ty::SecretTaintedBytes
            | Ty::SecretMixed
    )
}

/// Whether `ty` is one of the eight `string`/`bytes`-shaped atoms `tainted`/
/// `secret` apply to — every combination of the two qualifier bits over the
/// same base. Returns `Some(true)` for a `bytes`-based atom, `Some(false)`
/// for a `string`-based one, `None` for anything else (a scalar this axis
/// pair never touches, a class, `mixed`, ...).
pub(crate) fn qualifiable_base(ty: TypeId, interner: &TypeInterner) -> Option<bool> {
    match interner.get(ty) {
        Ty::String | Ty::TaintedString | Ty::SecretString | Ty::SecretTaintedString => Some(false),
        Ty::Bytes | Ty::TaintedBytes | Ty::SecretBytes | Ty::SecretTaintedBytes => Some(true),
        _ => None,
    }
}

/// Interns whichever of the eight `string`/`bytes`-shaped atoms `is_bytes`/
/// `tainted`/`secret` name — the one place that maps the two independent
/// qualifier bits back onto [`Ty`]'s one-atom-per-combination representation.
pub(crate) fn qualified_scalar(
    is_bytes: bool,
    tainted: bool,
    secret: bool,
    interner: &mut TypeInterner,
) -> TypeId {
    match (is_bytes, tainted, secret) {
        (false, false, false) => interner.string(),
        (false, true, false) => interner.tainted_string(),
        (false, false, true) => interner.secret_string(),
        (false, true, true) => interner.secret_tainted_string(),
        (true, false, false) => interner.bytes(),
        (true, true, false) => interner.tainted_bytes(),
        (true, false, true) => interner.secret_bytes(),
        (true, true, true) => interner.secret_tainted_bytes(),
    }
}

/// The same type with the `tainted` bit cleared, and everything else — the
/// `secret` axis, the base — left exactly as it was.
///
/// `rule:security/unclassified-parameter-refuses-tainted`'s admission is a **narrowing** of one qualifier at one kind of
/// position, and it is spelled as clearing the bit on the *argument* before
/// [`is_assignable`] sees it rather than as widening the parameter's declared
/// type. That is what keeps the diagnostic honest: the parameter is what a
/// mismatch names, and `expected tainted string` is a type no member declares
/// and no reader would recognise.
///
/// It reaches through a **union**, arm by arm, because that is the shape a
/// laundered value actually arrives in: `Core\Env::get` answers
/// `?tainted string`, so `$name ?? "default"` is a `string|tainted string`, and
/// a launderer that refused it would be refusing the only spelling an
/// environment read has. The admission does not weaken by reaching — every arm
/// is narrowed and then compared, so a union is admitted only where each of its
/// arms is — and [`carries_tainted`] reads the contagion back out.
///
/// It deliberately does **not** reach through `array<…>`, where
/// [`tainted_result`] does. The reach is not symmetric because the two
/// directions are not: setting the bit further than necessary refuses, and
/// clearing it further than necessary admits. An array's entries are cleared
/// only by [`untainted_entries`], and only for a parameter declared as an
/// array.
///
/// [`unsecret`] does not follow even into a union: `rule:core-classes/secret-reveal`'s escape hatch
/// is four parameters of two classes with no contagion to carry, so the same
/// reach would buy a `secret` admission nothing and cost the axis its posture —
/// being over-strict there is a refusal, not a leak.
pub(crate) fn untainted(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    if let Some(is_bytes) = qualifiable_base(ty, interner) {
        let secret = is_secret(ty, interner);
        return qualified_scalar(is_bytes, false, secret, interner);
    }
    match interner.get(ty).clone() {
        Ty::StringHoles { key, .. } => interner.string_holes(key, false),
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| untainted(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// [`untainted`] at every depth of `ty` where `expected` declares the plain
/// form: through a union, an array's element and a shape's fields.
///
/// The admission at an extension's contagious parameter
/// ([`MethodSig::reads_whole_arguments`]). The manifest cannot write `tainted`
/// in a type, so the image component's plan declares its pixels as `bytes`,
/// and the pixels a program read back from `raw()` are `tainted bytes`. The
/// call reads the bit back out with [`may_carry_outside_text`], which reaches
/// everything this clears, so the result is `tainted` and nothing is
/// laundered.
///
/// It follows `expected` because a shape's fields are compared invariantly
/// (`crate::expr::assign`'s `shape_satisfied`). A field the declaration
/// already types `tainted`, such as a `Core\Bytes::Source`, keeps its bit,
/// and a shape arm of a union is paired with the declared arm that has the
/// same keys.
pub(crate) fn untainted_toward(
    ty: TypeId,
    expected: TypeId,
    interner: &mut TypeInterner,
) -> TypeId {
    if ty == expected {
        return ty;
    }
    match (interner.get(ty).clone(), interner.get(expected).clone()) {
        (Ty::Array(elem, key), Ty::Array(want, _)) => {
            let elem = untainted_toward(elem, want, interner);
            interner.array_keyed(elem, key)
        }
        (Ty::Shape(fields), Ty::Shape(want)) => {
            let fields = fields
                .iter()
                .map(|field| {
                    let ty = match want.iter().find(|wanted| wanted.name == field.name) {
                        Some(wanted) => untainted_toward(field.ty, wanted.ty, interner),
                        None => field.ty,
                    };
                    crate::ty::ShapeField {
                        ty,
                        ..field.clone()
                    }
                })
                .collect();
            interner.shape(fields)
        }
        (Ty::Union(members), _) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| untainted_toward(member, expected, interner))
                .collect();
            interner.make_union(members)
        }
        (_, Ty::Union(arms)) if arms.contains(&ty) => ty,
        (Ty::Shape(fields), Ty::Union(arms)) => {
            let same_keys = arms.iter().copied().find(|&arm| match interner.get(arm) {
                Ty::Shape(want) => {
                    want.len() == fields.len()
                        && want
                            .iter()
                            .all(|wanted| fields.iter().any(|field| field.name == wanted.name))
                }
                _ => false,
            });
            match same_keys {
                Some(arm) => untainted_toward(ty, arm, interner),
                None => ty,
            }
        }
        (Ty::Array(..), Ty::Union(arms)) => {
            let array = arms
                .iter()
                .copied()
                .find(|&arm| matches!(interner.get(arm), Ty::Array(..)));
            match array {
                Some(arm) => untainted_toward(ty, arm, interner),
                None => ty,
            }
        }
        _ => untainted(ty, interner),
    }
}

/// [`untainted`], reaching through `array<…>` exactly as deep as `expected` is
/// an array, and nowhere else.
///
/// This is the admission at a classified parameter declared `array<…>`. A
/// `Core` row classifies one only when its element is written contagious,
/// laundered or neutral (`nvs_stdlib::registry::CoreTy::classification`), as
/// `Core\Str::join`'s parts, `Core\Html::attributes`' map and
/// `Core\Mail::send`'s recipients are, and an extension's list parameter is
/// contagious by `rule:security/extension-contagion`. So an
/// `array<tainted string>` argument is compared as the `array<string>` the
/// parameter declares. At a contagious one, `crate::expr::args`'
/// `carries_contagion` reads the bit back out through [`carries_tainted`],
/// which reaches arrays too. Following `expected` rather
/// than the argument keeps the reach to the parameter that admits it: a
/// parameter declared as a union or a scalar is narrowed by [`untainted`]
/// alone, so an `array<…>` inside a union arm is never cleared.
pub(crate) fn untainted_entries(
    ty: TypeId,
    expected: TypeId,
    interner: &mut TypeInterner,
) -> TypeId {
    let entries = match (interner.get(expected), interner.get(ty)) {
        (Ty::Array(want, _), Ty::Array(elem, key)) => Some((*want, *elem, *key)),
        _ => None,
    };
    match entries {
        Some((want, elem, key)) => {
            let elem = untainted_entries(elem, want, interner);
            interner.array_keyed(elem, key)
        }
        None => untainted(ty, interner),
    }
}

/// The same type with the `secret` bit cleared, and everything else — the
/// `tainted` axis, the base — left exactly as it was. [`untainted`]'s twin one
/// axis over, spelled the same way and for the same reason.
///
/// The one caller is [`Qual::Reveal`]'s argument admission: `rule:core-classes/secret-reveal`'s
/// escape hatch is a *narrowing* at four parameters of two classes, so it
/// clears the bit on the argument before [`is_assignable`] sees it rather than
/// widening what `Core\Secret::reveal` declares. Nothing else in the checker
/// removes `secret` — a checked conversion goes through
/// [`apply_qualifier_conversion_rule`], which decides both axes at once.
pub(crate) fn unsecret(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    match qualifiable_base(ty, interner) {
        Some(is_bytes) if is_secret(ty, interner) => {
            let tainted = is_tainted(ty, interner);
            qualified_scalar(is_bytes, tainted, false, interner)
        }
        _ if matches!(interner.get(ty), Ty::SecretMixed) => interner.mixed(),
        _ => ty,
    }
}

/// The same type with every `secret mixed` replaced by `mixed`, in the same
/// places [`mixed_admitting_secret`] puts one. An array literal written as an
/// argument that holds no `secret` value takes this type, so the widened
/// expectation its elements were checked against does not make it look
/// `secret`. Every other part is left as it was.
pub(crate) fn mixed_without_secret(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(ty).clone() {
        Ty::SecretMixed => interner.mixed(),
        Ty::Array(elem, key) => {
            let elem = mixed_without_secret(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Shape(fields) => {
            let fields = fields
                .iter()
                .map(|field| {
                    let mut field = field.clone();
                    field.ty = mixed_without_secret(field.ty, interner);
                    field
                })
                .collect();
            interner.shape(fields)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| mixed_without_secret(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The same type with every `mixed` replaced by `secret mixed`: the atom, an
/// array's element, a shape's field and a union's member. Every other part is
/// left as it was, so a `secret` value still does not fit a plain `string`.
///
/// The readers are a `Core` row's argument and an extension's argument. Each
/// is compared with this type so that one refusal reports the value, with a
/// code of its own, and not a type mismatch beside it. A `Core` member that has
/// no refusal of its own gets [`reject_secret_mixed_argument`]'s, and only the
/// classes of [`TAKES_SECRET_MIXED`] keep the value.
/// [`reject_secret_extension_argument`] asks its question against this type,
/// so a `secret` argument is admitted there and then refused. A parameter the
/// program declares `mixed` does not take a `secret` value.
///
/// An array literal written as an argument checks its elements against this
/// type too, so `[[$token]]` at `array<array<mixed>>` is judged once, at the
/// argument, as `[$token]` at `array<mixed>` is.
/// [`mixed_without_secret`] is the inverse, for a literal that holds no
/// `secret` value.
pub(crate) fn mixed_admitting_secret(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(ty).clone() {
        Ty::Mixed => interner.secret_mixed(),
        Ty::Array(elem, key) => {
            let elem = mixed_admitting_secret(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Shape(fields) => {
            let fields = fields
                .iter()
                .map(|field| {
                    let mut field = field.clone();
                    field.ty = mixed_admitting_secret(field.ty, interner);
                    field
                })
                .collect();
            interner.shape(fields)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| mixed_admitting_secret(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The same type with `tainted` and `secret` cleared at every atom, inside an
/// array's element and in every member of a union. This is the type a value
/// has at run time, where no qualifier exists.
///
/// The one reader is [`crate::expr::type_test::always_holds`], which asks a
/// question about run time. A type that leaves the checker is never built
/// from it, so nothing is laundered.
pub(crate) fn erased_qualifiers(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    if let Some(is_bytes) = qualifiable_base(ty, interner) {
        return qualified_scalar(is_bytes, false, false, interner);
    }
    match interner.get(ty).clone() {
        Ty::SecretMixed => interner.mixed(),
        Ty::StringHoles { key, .. } => interner.string_holes(key, false),
        Ty::Array(elem, _) => {
            let key = interner.array_enum_key(ty);
            let elem = erased_qualifiers(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| erased_qualifiers(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The same type with `secret` set wherever the type can carry it — the atom
/// itself, an array's element, or every member of a union — and unchanged
/// where it cannot. [`tainted_result`]'s twin one axis over: a conversion out
/// of a `?secret string` or an `array<secret string>` keeps the bit across
/// `as string`, `as ?string` and `as array<string>`. `mixed` is set to
/// `secret mixed`, the third carrier.
pub(crate) fn secret_result(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    if let Some(is_bytes) = qualifiable_base(ty, interner) {
        let tainted = is_tainted(ty, interner);
        return qualified_scalar(is_bytes, tainted, true, interner);
    }
    match interner.get(ty).clone() {
        Ty::Mixed => interner.secret_mixed(),
        Ty::Array(elem, key) => {
            let elem = secret_result(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| secret_result(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => ty,
    }
}

/// The same type with `tainted` set wherever the type can carry it — the atom
/// itself, an array's element, or every member of a union — and unchanged
/// where it cannot.
///
/// It reaches through `array<…>` and a union because that is where a
/// contagious member's answer actually lands: `Core\Str::split` hands back an
/// `array<string>` and `Core\Str::after` a `?string`, and a result that
/// dropped the qualifier on the way through either would be laundering by
/// return type. Nothing else is reached into — a shape's or an object's own
/// fields are qualified where they are written, not here — which is exactly
/// the case [`admits_tainted_argument`] refuses the argument for rather than
/// laundering it. An extension method's result is the one shape whose fields
/// are all its call's output, and it writes its own
/// [`RareSig::contagious_return`](crate::signatures::RareSig::contagious_return) that reaches them ([`contagious_result`]).
///
/// It also reaches each type argument of a `Core` class whose arguments are
/// slices of what the member read, such as `Core\Csv\Rows<string>`
/// (`nvs_stdlib::registry::CELL_CLASSES`). No other class is reached.
pub(crate) fn tainted_result(ty: TypeId, interner: &mut TypeInterner) -> TypeId {
    if let Some(is_bytes) = qualifiable_base(ty, interner) {
        let secret = is_secret(ty, interner);
        return qualified_scalar(is_bytes, true, secret, interner);
    }
    match interner.get(ty).clone() {
        // `rule:types/string-holes`: the text between the holes is the
        // caller's, so the qualifier stays on it.
        Ty::StringHoles { key, .. } => interner.string_holes(key, true),
        Ty::Array(elem, key) => {
            let elem = tainted_result(elem, interner);
            interner.array_keyed(elem, key)
        }
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| tainted_result(member, interner))
                .collect();
            interner.make_union(members)
        }
        Ty::Class(qname, args)
            if !args.is_empty()
                && qname.is_core()
                && nvs_stdlib::registry::holds_cells_of_its_source(qname.as_str()) =>
        {
            let args: Vec<TypeId> = args
                .iter()
                .map(|&arg| tainted_result(arg, interner))
                .collect();
            interner.generic_class(qname, args)
        }
        _ => ty,
    }
}

/// The declared type with the element of each `array<T>`, `Iterable<T>` and
/// `Iterator<T>` member set `tainted`, and every other member left as it was.
///
/// The admission at a [`Qual::Neutral`] walk parameter, `Core\IO::writeStream`'s
/// chunks. [`untainted_entries`] clears the bit on an argument, which cannot
/// reach a class: `Core\Request\BodyStream` fixed `Iterable<tainted bytes>` in
/// its own declaration, and a generic argument is invariant. So the call
/// compares that argument against this twin instead, and the array arm is
/// tainted with the others because [`untainted_entries`] reaches an array only
/// where the whole parameter is one. Nothing is widened past the element: an
/// `Iterable<int>` argument still meets `Iterable<int>`, since an `int` has no
/// `tainted` form, and the mismatch names the declared type.
pub(crate) fn tainted_walks(declared: TypeId, interner: &mut TypeInterner) -> TypeId {
    match interner.get(declared).clone() {
        Ty::Class(q, args)
            if args.len() == 1
                && (q.as_str() == nvs_hir::interfaces::ITERABLE
                    || q.as_str() == nvs_hir::interfaces::ITERATOR) =>
        {
            let elem = tainted_result(args[0], interner);
            interner.generic_class(q, vec![elem])
        }
        Ty::Array(..) => tainted_result(declared, interner),
        Ty::Union(members) => {
            let members: Vec<TypeId> = members
                .iter()
                .map(|&member| tainted_walks(member, interner))
                .collect();
            interner.make_union(members)
        }
        _ => declared,
    }
}

/// `rule:security/unclassified-parameter-refuses-tainted`'s admission as one question: does a parameter the registry
/// classified `qual` accept an argument carrying `tainted`?
///
/// * A [`Qual::Sink`] never does — that is the whole of `rule:security/sink-predicate` — and
///   neither does an unclassified parameter, which is the flipped default of
///   `rule:security/unclassified-parameter-refuses-tainted` and every parameter
///   of a signature that is not a `Core` row ([`MethodSig::param_quals`]).
/// * [`Qual::Neutral`] and [`Qual::Launder`] always do, for one reason:
///   neither puts a byte of the argument into the answer, so there is nothing
///   for the qualifier to be carried into. `Launder` is not named in that rule's
///   own sentence and follows from its definition — a member that removes the
///   qualifier and refused to be handed one would launder nothing.
/// * [`Qual::Contagious`] does **only where the result can carry the qualifier
///   back out**, which is what `tainted_result` answering something different
///   means. That conservative half is deliberate: admitting a tainted argument
///   into a member whose return type has nowhere to put the bit is laundering,
///   and AGENTS.md's ordering does not trade security for a call that
///   compiles. A member in that position is either mis-classified — an answer
///   carrying no byte of any argument is `Neutral` — or answers a shape or an
///   object, whose fields are a slice of their own. A result that is all
///   `mixed` carries it too, because text out of `mixed` is `tainted`.
///
/// * [`Qual::Reveal`] does, for [`Qual::Contagious`]'s reason and not for
///   [`Qual::Launder`]'s: the mark removes `secret`, which says nothing about
///   `tainted`, so a `tainted secret string` handed to `Core\Secret::reveal`
///   answers a `tainted string` and the bit has somewhere to go.
///
/// Only the `tainted` axis is decided here. `secret` is refused at every mark
/// but one: whether a `Neutral` parameter launders `secret` is a laundering
/// decision `rule:security/sink-predicate` owes an answer to, and being over-strict costs a refusal
/// rather than a leak. [`Qual::Reveal`] is the one mark that answers
/// differently — `rule:core-classes/secret-reveal`'s named escape hatch, written by
/// `nvs_stdlib::secret`'s rows and `nvs_stdlib::password`'s two and by no
/// others — and its `secret` admission is
/// [`admits_secret_argument`]'s, so that one question is asked in one place
/// rather than folded in here.
pub(crate) fn admits_tainted_argument(
    qual: Option<Qual>,
    return_ty: TypeId,
    interner: &mut TypeInterner,
) -> bool {
    match qual {
        None | Some(Qual::Sink) => false,
        Some(Qual::Neutral | Qual::Launder | Qual::Reveal) => true,
        Some(Qual::Contagious) => {
            tainted_result(return_ty, interner) != return_ty || all_unchecked(return_ty, interner)
        }
    }
}

/// Whether every value of `ty` is `mixed`, or an array of it. Text out of
/// `mixed` is `tainted` (`rule:security/taint-propagation`), so a contagious
/// member answering it, such as `Core\Json::decode`, carries the mark with
/// nothing written on the return type. [`carries_unchecked`] is not this
/// question: a union with a class in it has fields the mark does not reach.
fn all_unchecked(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Mixed | Ty::SecretMixed => true,
        Ty::Array(elem, _) => all_unchecked(*elem, interner),
        _ => false,
    }
}

/// [`admits_tainted_argument`] for the parameter at `index` of `sig`: a
/// [`Qual::Contagious`] parameter of a signature that writes its own
/// [`RareSig::contagious_return`](crate::signatures::RareSig::contagious_return) admits a `tainted` argument, because that
/// return carries the qualifier wherever the answer has text. Every other
/// parameter is asked [`admits_tainted_argument`]'s question unchanged.
pub(crate) fn admits_tainted_argument_at(
    sig: &MethodSig,
    index: usize,
    interner: &mut TypeInterner,
) -> bool {
    match (sig.qual_at(index), sig.rare().contagious_return) {
        (Some(Qual::Contagious), Some(_)) => true,
        (qual, _) => admits_tainted_argument(qual, sig.return_ty, interner),
    }
}

/// What a call to `sig` answers when one of its contagious arguments carried
/// `tainted`: the signature's own [`RareSig::contagious_return`](crate::signatures::RareSig::contagious_return) when it
/// writes one, and otherwise [`tainted_result`] of `returned`, the return
/// type after the call site bound `static` and the type variables.
pub(crate) fn contagious_result(
    sig: Option<&MethodSig>,
    returned: TypeId,
    interner: &mut TypeInterner,
) -> TypeId {
    match sig.and_then(|sig| sig.rare().contagious_return) {
        Some(tainted) => tainted,
        None => tainted_result(returned, interner),
    }
}

/// Whether a parameter classified `qual` accepts a `secret` argument —
/// `rule:core-classes/secret-reveal`, which is one mark and, in the registry that writes it, two
/// classes wide: `Core\Secret`, which is the escape hatch, and `Core\Password`,
/// whose `hash` and `verify` are the one *operation* on a password that
/// legitimately answers something that is not one. That roster is closed and
/// checked, in `crate::core_lib`'s
/// `reveal_and_the_password_helpers_are_the_only_launderers_of_secret`.
///
/// [`admits_tainted_argument`]'s counterpart, and deliberately not a clause
/// inside it: the two axes are independent bits and a caller asking about one
/// must not be answered about the other. Every other mark refuses, which is
/// what makes a reveal greppable — a `secret` value reaches an ordinary `Core`
/// member only through a call that says so by name.
///
/// The answer's own qualifier is not this function's question. The parameter
/// is declared unqualified, so `secret` drops by not being in the return type;
/// `tainted` survives because [`Qual::Reveal`] carries contagion exactly as
/// [`Qual::Contagious`] does (`crate::expr::args`'s `carries_contagion`).
pub(crate) fn admits_secret_argument(qual: Option<Qual>) -> bool {
    matches!(qual, Some(Qual::Reveal))
}

/// `rule:security/taint-propagation` / `rule:security/secret-propagation`: what an `as` conversion's result carries on
/// the `tainted`/`secret` axes. A checked conversion that already throws on
/// a malformed shape — `uint`, `int`, `float`, `bool`, an enum's backing
/// type — removes `tainted` on success for free, since none of those targets
/// carry it to begin with. A `secret` operand never reaches such a target:
/// [`reject_secret_conversion_loss`] refuses the conversion first, so the
/// result type here never drops `secret`. Otherwise `to` is itself one of the
/// eight `string`/`bytes` atoms, and `from`'s qualifiers cross into it
/// unconditionally — including the identity-shaped `tainted string as
/// string`/`secret string as string`, which are not themselves
/// shape-proving conversions and must not silently launder; that would be
/// exactly the bypass this whole mechanism exists to close.
///
/// Both bits are read off the operand with [`carries_tainted`]'s and
/// [`carries_secret`]'s reach, and set on the target with [`tainted_result`]'s
/// and [`secret_result`]'s, so a `?tainted string`, a `?secret string` or an
/// `array<secret string>` keeps its qualifier across `as string`, `as ?string`
/// and `as array<string>`.
///
/// An operand that [`carries_unchecked`] is the one source that *adds* a
/// qualifier: text out of `mixed` is `tainted`, so the target is answered
/// with the bit set wherever [`tainted_result`] can set it — `as string`,
/// `as ?string`, `as bytes`, `as array<string>`, and `as secret string` as
/// `secret tainted string`. A target with no text in it — `int`, an enum, a
/// set of allowed values — is answered unchanged, for the laundering reason
/// above.
///
/// **An array arm adds nothing to a target with no array in it.** `as` never
/// turns an array into a scalar: `array as string` throws
/// (`rule:types/conversion`). So the `mixed` inside a union's `array<mixed>`
/// arm cannot reach a `string` target, and `Core\Config::setting`'s
/// `?(string|…|array<mixed>)` converts `as string` to a plain `string`. A
/// target that holds an array still reads every arm.
///
/// The keys of an array target follow [`outside_keys_kept`].
pub(crate) fn apply_qualifier_conversion_rule(
    from: TypeId,
    to: TypeId,
    interner: &mut TypeInterner,
) -> TypeId {
    let unchecked = if holds_array(to, interner) {
        carries_unchecked(from, interner)
    } else {
        unchecked_outside_arrays(from, interner)
    };
    let to = outside_keys_kept(from, to, interner);
    let to = if unchecked || carries_tainted(from, interner) {
        tainted_result(to, interner)
    } else {
        to
    };
    if carries_secret(from, interner) {
        secret_result(to, interner)
    } else {
        to
    }
}

/// `rule:security/secret-propagation`: a `secret` operand converts only to a
/// target that can carry `secret`. That is a target where [`secret_result`]
/// sets a bit, such as `string`, `?bytes` or `array<string>`. `as int`, `as
/// bool`, an enum, a class and `mixed` have no `secret` form, so the
/// conversion does not compile ([`code::E_SECRET_CONVERSION_LOSES_SECRET`]).
/// The help names `Core\Secret::reveal`, the one call that removes the
/// qualifier and says why.
///
/// A shape proof says nothing about confidentiality, so `tainted`'s launderer
/// does not apply here. The caller asks this only where no other refusal
/// reported the conversion (`rule:types/one-mistake-reports-once`).
pub(crate) fn reject_secret_conversion_loss(
    from: TypeId,
    to: TypeId,
    span: Span,
    position: ErasingPosition,
    env: &mut Env<'_>,
) {
    debug_assert_eq!(position, ErasingPosition::Conversion);
    let kept = match carries_secret(from, env.interner) {
        true => secret_result(to, env.interner),
        false => to,
    };
    if !carries_secret(from, env.interner) || carries_secret(kept, env.interner) {
        report_secret_contents_lost(from, kept, span, position, env);
        return;
    }
    let described_from = env.interner.describe(from);
    let described_to = env.interner.describe(to);
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_CONVERSION_LOSES_SECRET,
            format!("`{described_from}` cannot be converted to `{described_to}`"),
        )
        .with_primary(span, "converted here")
        .with_help(format!(
            "`{described_to}` has no `secret` form, so the value would stop being secret. To \
             convert it, write `Core\\Secret::reveal($value, \"reason\") as {described_to}`. The \
             reason says why the value may be used as plain data."
        )),
    );
}

/// `rule:security/secret-propagation`, one level in: a value with a `secret`
/// inside it is not read at a type that does not say so
/// ([`secret_contents_lost`]). `$row as object` over `{key: secret string}`,
/// and `$m is callable` over a `secret mixed`, would give the secret back as
/// `mixed`. Reports [`code::E_SECRET_CONVERSION_LOSES_SECRET`] and answers
/// whether it did.
pub(crate) fn report_secret_contents_lost(
    from: TypeId,
    to: TypeId,
    span: Span,
    position: ErasingPosition,
    env: &mut Env<'_>,
) -> bool {
    let Some(lost) = secret_contents_lost(from, to, position, env) else {
        return false;
    };
    let from = env.interner.describe(from);
    let lost = env.interner.describe(lost);
    let (message, label, help) = match position {
        ErasingPosition::TypeTest => (
            format!("a `{from}` value cannot be tested for `{lost}`"),
            "tested here",
            "Test for a class of your program, or for the full type of a function, such as \
             `callable(): secret string`",
        ),
        _ => (
            format!("`{from}` cannot be converted to `{lost}`"),
            "converted here",
            "Keep the value at its own type, or read the secret part and reveal it with \
             `Core\\Secret::reveal($value, \"reason\")`",
        ),
    };
    env.diags.report(
        Diagnostic::error(code::E_SECRET_CONVERSION_LOSES_SECRET, message)
            .with_primary(span, label)
            .with_help(format!(
                "a secret inside the value would become plain data, because `{lost}` does not \
                 say that it is `secret`. {help}"
            )),
    );
    true
}

/// The `Core` options declared `callable` that take a function with a `secret`
/// result. The member compares the result or tests it, and never prints it or
/// gives it back. `Core\Cli::select`'s `labels` prints it, so it is not here,
/// and a new option fails closed.
const TAKES_SECRET_RESULT: &[&str] = &["by", "comparator", "validate"];

/// `ty` with a callable whose result contains a `secret` read as a bare
/// `callable`, when the `Core` option `name` takes one
/// ([`TAKES_SECRET_RESULT`]). Every other type is returned unchanged.
pub(crate) fn bare_callable_option(ty: TypeId, name: &str, interner: &mut TypeInterner) -> TypeId {
    if TAKES_SECRET_RESULT.contains(&name) && matches!(interner.get(ty), Ty::CallableSig { .. }) {
        interner.callable()
    } else {
        ty
    }
}

/// `rule:security/secret-sinks-refuse`: a `secret`-qualified value converted `as Core\Html\Markup`
/// is refused with a diagnostic naming the qualifier specifically, ahead of
/// [`reject_computed_markup_conversion`]'s generic "must be written in the
/// code" one — escaping (that rule's whole reason for diverging from `tainted`'s
/// auto-escape default) neutralizes injection risk, not exposure, so it is
/// the wrong tool here regardless of how the value was produced. In
/// practice a `secret` value is never a literal token to begin with (nothing
/// grants `secret` ambiently — `rule:security/secret-qualifier` — so it only ever reaches this
/// point through a declared binding), meaning the generic literal check
/// alone would already refuse it; this exists to give that refusal its own,
/// more specific reason. Scoped to a conversion whose target actually
/// resolves to `Core\Html\Markup`, same as its sibling; the inline
/// `<?= expr ?>`/templating-helper interpolation position `rule:security/secret-sinks-refuse` also
/// names waits on `Core\Html` actually existing (see the crate docs' known
/// gaps).
pub(crate) fn reject_secret_markup_conversion(
    inner_ty: TypeId,
    to: TypeId,
    span: Span,
    env: &mut Env<'_>,
) {
    let Ty::Class(qname, _) = env.interner.get(to) else {
        return;
    };
    if qname.as_str() != crate::CORE_HTML_MARKUP_CLASS {
        return;
    }
    if !carries_secret(inner_ty, env.interner) {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_MARKUP_UNSUPPORTED,
            "a `secret` value cannot be converted `as Markup`. Escaping makes a value safe \
             to put in HTML, but it does not keep the value secret",
        )
        .with_primary(span, "converted here")
        .with_help("reveal it explicitly first with `Core\\Secret::reveal(..., \"reason\")`"),
    );
}

/// `rule:core-classes/html-auto-escape`: `as Core\Html\Markup` trusts only a string literal —
/// a `tainted` value, or any other runtime-computed one, can never become
/// trusted markup this way, closing "compute the escape-defeating payload at
/// runtime, then cast it." Scoped to a conversion whose target actually
/// resolves to `Core\Html\Markup`; every other target is untouched. The rest
/// of that rule (auto-escaping a non-`Markup` interpolation, `Markup + Markup`)
/// waits on `Core\Html` actually existing as a stdlib class.
///
/// The help follows the operand's type `inner_ty`. An operand that is already
/// a `Markup` needs no conversion, and one that can hold a `Markup` object
/// (`mixed`, `?Markup`, `object`, a union) needs an `is` test, which narrows
/// it. Only an operand that cannot be one is told to build or escape it.
pub(crate) fn reject_computed_markup_conversion(
    inner: &Expr,
    inner_ty: TypeId,
    to: TypeId,
    span: Span,
    env: &mut Env<'_>,
) {
    let Ty::Class(qname, _) = env.interner.get(to) else {
        return;
    };
    if qname.as_str() != crate::CORE_HTML_MARKUP_CLASS {
        return;
    }
    if is_literal_string(inner) {
        return;
    }
    let help = if inner_ty == to {
        "the value is already a `Core\\Html\\Markup`. Remove `as Core\\Html\\Markup`"
    } else if members::can_hold_an_object(inner_ty, env.interner)
        && !operators::types_are_disjoint(inner_ty, to, env)
    {
        "if the value can already be a `Core\\Html\\Markup` object, test it with \
         `is Core\\Html\\Markup`. That test narrows the value to `Markup`"
    } else {
        "build the markup from strings written in the code, or escape the value with a `Core\\Html` \
         method. For HTML that your program trusts, call `Core\\Html::fromSource` with a written reason"
    };
    env.diags.report(
        Diagnostic::error(
            code::E_MARKUP_NEEDS_WRITTEN_STRING,
            "only a string written directly in the code can be converted `as Markup`. A \
             computed or `tainted` value cannot become trusted markup this way",
        )
        .with_primary(span, "converted here")
        .with_help(help),
    );
}

/// Whether `expr` is a literal string token, unwrapping any enclosing
/// parentheses — `("text")` is exactly as trusted as `"text"` for
/// [`reject_computed_markup_conversion`]'s purposes.
pub(crate) fn is_literal_string(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Str(_) => true,
        ExprKind::Paren(inner) => is_literal_string(inner),
        _ => false,
    }
}

/// Whether `qname` is `Throwable` or reaches it by walking its `extends`
/// chain — the same reachability question [`nvs_hir::implements_interface`]
/// already answers for `Comparable`/`Stringable`.
///
/// One root is enough because `Throwable` is the only one:
/// every other exception class, seeded or user-declared, descends from it
/// through links `nvs_hir::seed_exception_tree` put in the graph.
pub(crate) fn is_throwable_shaped(
    qname: &QName,
    signatures: &crate::signatures::SignatureTable,
    graph: &ClassGraph,
) -> bool {
    crate::above::implements_interface_named(qname, nvs_hir::errors::ROOT, signatures, graph)
}

/// `rule:security/secret-sinks-refuse`: a `Throwable`-shaped class's constructor message argument
/// (its first positional argument) refuses a `secret`-qualified value —
/// closing the common real-world leak of a credential ending up in a stack
/// trace or an error page, the same "sink requires the plain type" shape
/// `rule:core-classes/db-one-api` already gives `Core\Db`'s query text. `first_arg_ty` is the
/// already-checked type [`check_args_typed`] computed for that argument, so
/// this never re-walks (and re-diagnoses) the expression itself. `Throwable`/
/// `Exception`/`Error` have no declared stdlib member table yet, so this is
/// scoped to the constructor call shape alone — "anywhere a message is later
/// composed" (e.g. through a setter) is not modeled this slice.
pub(crate) fn reject_secret_throwable_message(
    qname: &QName,
    first_arg_ty: Option<TypeId>,
    span: Span,
    env: &mut Env<'_>,
) {
    if !is_throwable_shaped(qname, env.signatures, env.graph) {
        return;
    }
    let Some(ty) = first_arg_ty else {
        return;
    };
    if !carries_secret(ty, env.interner) {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_THROWABLE_MESSAGE,
            "a `secret`-qualified value cannot be passed as a `Throwable` message; it would \
             surface in a stack trace or an error page",
        )
        .with_primary(span, "secret value used as the message here")
        .with_help("reveal it explicitly first with `Core\\Secret::reveal(..., \"reason\")`"),
    );
}

/// `rule:security/secret-sinks-refuse`'s debug-dump sink at its *call-site* half, which is how
/// `rule:errors/record-transformations`'s redaction row states it: a property whose declared type carries
/// `secret` becomes a Redacted node, and a `secret` value handed straight to
/// the dump is refused by `nvs check`. The two halves are one rule about one
/// record seen from its two ends — what the walk finds behind an object, and
/// what the author wrote at the site — and only the second is still visible
/// as a *type*, which is why it is checked here at all: both members declare
/// `mixed ...$values`/`mixed $value`, a parameter a `secret string`
/// satisfies, so the qualifier survives nowhere below this point. That is the
/// same mechanism split `rule:security/secret-sinks-refuse` already makes for
/// `Core\Log::write`, and that rule is that argument's one home.
///
/// **`render` is refused on the same terms as `dump`, and not as an
/// extension of the item that added this.** `rule:errors/record-transformations`'s closing paragraph
/// makes the renderings non-bypassable — there is no `dumpRaw` and no
/// rendering selected by an argument — so a member that answers the record's
/// text as a `Core\Cli\Text` carrier is the same disclosure one `echo` later,
/// and its terminal bullet refuses that value with **no `Core\Cli\Text`
/// bypass** in any case. Refusing only `dump` would leave
/// `echo Core\Debug::render($secret)` as the way round both bullets.
///
/// Scoped to the arguments this call actually writes, in written order, so a
/// `dump($a, $secret, $b)` names the one it is about, and asked with
/// [`contains_secret`]: a dump is written *through* the composites it is
/// handed, so an `array<secret string>` is as disclosing as the element, and
/// the argument that carries one is the same shape the serialiser sink
/// refuses. What it does not reach is a `secret` value held in a *property*,
/// which reaches the walk rather than the site and is the Redacted node this
/// row's other half owns — and a `...$xs` spread, which hands over a subject
/// whose *element* type carries the qualifier.
pub(crate) fn reject_secret_debug_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Debug" || !matches!(member, "dump" | "render") {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for (arg, &ty) in list.iter().zip(arg_types) {
        if !contains_secret(ty, env.interner) {
            continue;
        }
        env.diags.report(
            Diagnostic::error(
                code::E_SECRET_DEBUG_ARGUMENT,
                format!(
                    "a `secret`-qualified value cannot be passed to \
                     `Core\\Debug::{member}`; a dump is written to be read by a person, so \
                     the value would be disclosed rather than used"
                ),
            )
            .with_primary(arg.value.span, "secret value dumped here")
            .with_help(
                "reveal it explicitly first with `Core\\Secret::reveal(..., \"reason\")`; a \
                 `secret`-typed *property* of a dumped object needs nothing — the record \
                 redacts it",
            ),
        );
    }
}

/// Whether `ty` carries `rule:security/secret-qualifier`'s `secret` anywhere a serialiser would
/// walk to: on the type itself, or on an element, a field or a member of the
/// composites a written value takes. [`is_secret`] answers the atom; this
/// answers the whole value, which is what `rule:security/secret-sinks-refuse`'s serialiser bullet
/// asks for — "a `secret` anywhere in the value it walks".
///
/// It stops at a class, deliberately: a `secret`-typed *property* of an
/// object being encoded is the run-time walk's question, the same split
/// [`reject_secret_boundary_argument`] documents, and a static rule reaching
/// into it would answer half of it twice.
pub(crate) fn contains_secret(ty: TypeId, interner: &TypeInterner) -> bool {
    if is_secret(ty, interner) {
        return true;
    }
    match interner.get(ty) {
        Ty::Array(elem, _) => contains_secret(*elem, interner),
        Ty::Shape(fields) => fields.iter().any(|f| contains_secret(f.ty, interner)),
        Ty::CoreShape(shape) => shape
            .fields
            .iter()
            .any(|field| contains_secret(field.ty, interner)),
        Ty::Union(members) | Ty::Intersection(members) => {
            members.iter().any(|&m| contains_secret(m, interner))
        }
        // A collection's type arguments are what it holds, and its contents
        // have no mark at run time.
        Ty::Class(_, args) => args.iter().any(|&arg| contains_secret(arg, interner)),
        // Whoever has the callable can call it and has the result.
        Ty::CallableSig { ret, .. } => contains_secret(*ret, interner),
        _ => false,
    }
}

/// The first member of `to` that would take a `secret` out of a value of
/// `from` without its mark: a type with contents that says nothing about them,
/// or that names other contents. An `object`, a bare `callable`, a `mixed`, a
/// shape, an array and a class with type arguments are such types.
///
/// Each pair of members is asked alone. A member of `from` that has no `secret`
/// cannot lose one, a pair with no value in common never meets, and a pair that
/// an assignment accepts keeps the mark. A class with no type argument has its
/// own declaration, so it keeps what it says.
///
/// `$x is callable(): string` compares the whole written signature at run time,
/// the marks included, so a type test on one loses nothing.
pub(crate) fn secret_contents_lost(
    from: TypeId,
    to: TypeId,
    position: ErasingPosition,
    env: &mut Env<'_>,
) -> Option<TypeId> {
    if !contains_secret(from, env.interner) {
        return None;
    }
    let sources = env.interner.union_members(&from).to_vec();
    let targets = env.interner.union_members(&to).to_vec();
    for target in targets {
        let forgets = match env.interner.get(target) {
            Ty::Mixed | Ty::Object | Ty::Callable | Ty::Iterable | Ty::Shape(_) | Ty::Array(..) => {
                true
            }
            Ty::CallableSig { .. } => position != ErasingPosition::TypeTest,
            Ty::Class(_, args) => !args.is_empty(),
            _ => false,
        };
        if !forgets || contains_secret(target, env.interner) {
            continue;
        }
        for &source in &sources {
            // A `callable` is no value of a declared `object`, and `as object`
            // still converts one.
            let converts = matches!(env.interner.get(source), Ty::CallableSig { .. })
                && matches!(env.interner.get(target), Ty::Object);
            if contains_secret(source, env.interner)
                && (converts || !super::operators::types_are_disjoint(source, target, env))
                && !super::assign::is_assignable(
                    source,
                    target,
                    env.interner,
                    env.graph,
                    env.signatures,
                )
            {
                return Some(target);
            }
        }
    }
    None
}

/// Whether `ty` carries `tainted` or `secret` anywhere in a value of it: the
/// atom, an array's element or key, a field, a union or intersection member, a
/// class's type argument, or a callable's parameter or result.
///
/// Neither qualifier exists at run time, so a store that is checked only there
/// cannot keep one. The keyed write in `super::assign` asks this to decide
/// whether a value needs the static check against every property the key can
/// name. It reaches further than [`contains_secret`] on purpose: reaching too
/// far here only asks for a stricter check.
pub(crate) fn carries_qualifier(ty: TypeId, interner: &TypeInterner) -> bool {
    if is_tainted(ty, interner) || is_secret(ty, interner) {
        return true;
    }
    match interner.get(ty) {
        // The keys of an `array<tainted string, T>` are outside text too.
        Ty::Array(_, Some(key)) if interner.is_outside_key(*key) => true,
        Ty::Array(elem, _) => carries_qualifier(*elem, interner),
        Ty::Shape(fields) => fields.iter().any(|f| carries_qualifier(f.ty, interner)),
        Ty::CoreShape(shape) => shape
            .fields
            .iter()
            .any(|field| carries_qualifier(field.ty, interner)),
        Ty::Union(members) | Ty::Intersection(members) => {
            members.iter().any(|&m| carries_qualifier(m, interner))
        }
        Ty::CallableSig { params, ret } => {
            carries_qualifier(*ret, interner)
                || params.iter().any(|&p| carries_qualifier(p, interner))
        }
        // `mixed` and its family have no qualifier written on them, and a
        // write of one is checked as `mixed` is.
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable | Ty::TypeVar(_) => false,
        // A class carries what [`text_class`] says: its type arguments, or
        // `tainted` for a source of request bytes and an unknown `Core` name.
        _ => match text_class(ty, interner) {
            TextClass::Tainted => true,
            TextClass::Clean | TextClass::NoText => false,
            TextClass::Holds(children) => children
                .iter()
                .any(|&child| carries_qualifier(child, interner)),
        },
    }
}

/// A place a value goes with no static type to check it against, for
/// [`reject_qualified_untyped_value`]'s message and help.
#[derive(Clone, Copy)]
pub(crate) enum UntypedTarget {
    /// An argument of a call through a bare `callable`.
    Callable,
    /// An argument of a method call on a `mixed` receiver.
    ErasedReceiver,
    /// A `...` argument into a callable whose parameters do not all take its
    /// element.
    Spread,
    /// The value of a property write through `mixed`, `object` or a shape
    /// that does not list the name.
    ErasedWrite,
    /// A value argument of a `Core` member that hands it to code the program
    /// picks by name at run time (`nvs_stdlib::registry::ParamText::Dispatched`).
    Dispatched,
}

impl UntypedTarget {
    /// The [`ErasingPosition`] this target is one form of.
    pub(crate) const fn position(self) -> ErasingPosition {
        match self {
            Self::Callable | Self::ErasedReceiver | Self::Spread => ErasingPosition::UntypedCall,
            Self::ErasedWrite => ErasingPosition::ErasedWrite,
            Self::Dispatched => ErasingPosition::Reflection,
        }
    }
}

/// `rule:types/callable-signature`'s and `rule:types/erased-member-access`'s
/// qualifier half: a value that carries `tainted`, `secret` or text out of
/// `mixed` does not go where no static type checks it. Answers whether it
/// reported.
///
/// Neither qualifier exists at run time, and the check a call through a bare
/// `callable` or an erased write makes there tests the representation alone.
/// So the parameter or the property it reaches takes the value at its own
/// declared type, which is plain `string` as often as not, and the qualifier
/// is gone without a word. This call site is the last place it is visible.
///
/// "Carries" is [`carries_qualifier`] or [`carries_unchecked`]. A `mixed`
/// value counts, because text out of it is `tainted` by rule
/// (`rule:security/taint-propagation`), and the parameter it lands in reads it
/// as plain text. A callable whose signature names a qualifier counts too: its
/// result is qualified, and the code it reaches may read it as plain.
///
/// **What it spends:** nothing at run time. A program that passes outside text
/// through a bare `callable` writes the parameter types, such as
/// `callable(mixed): void`.
pub(crate) fn reject_qualified_untyped_value(
    ty: TypeId,
    span: Span,
    target: UntypedTarget,
    env: &mut Env<'_>,
) -> bool {
    debug_assert!(matches!(
        target.position(),
        ErasingPosition::UntypedCall | ErasingPosition::ErasedWrite | ErasingPosition::Reflection
    ));
    if env.interner.is_error(ty) {
        return false;
    }
    let what = if contains_secret(ty, env.interner) {
        "`secret`"
    } else if carries_qualifier(ty, env.interner) {
        "`tainted`"
    } else if carries_unchecked(ty, env.interner) {
        "`mixed`"
    } else {
        return false;
    };
    // The typed form the help names takes the value's own type, so a `secret`
    // argument is shown a parameter that takes `secret`.
    let typed = env.interner.describe(ty);
    let (place, help) = match target {
        UntypedTarget::Callable => (
            "to a `callable` with no parameter types",
            format!(
                "Write the parameter types on the `callable`, such as \
                 `callable({typed}): void`. Or check the value before you pass it."
            ),
        ),
        UntypedTarget::ErasedReceiver => (
            "to a method of a `mixed` value",
            "The method is known only when the program runs, so its parameter types are not \
             known. Test the receiver with `$x is ClassName` first."
                .to_owned(),
        ),
        UntypedTarget::Spread => (
            "with `...` to a `callable` whose parameters do not take it",
            "Write parameter types that take each element. Or check each element before you \
             pass it."
                .to_owned(),
        ),
        UntypedTarget::ErasedWrite => (
            "to a property of a value whose class is not known",
            "The property type is known only when the program runs. Test the receiver with \
             `$x is ClassName` first."
                .to_owned(),
        ),
        UntypedTarget::Dispatched => (
            "to a method or property that `Core\\Reflect` picks by name",
            "The parameter type is known only when the program runs. Call the method or \
             write the property directly, or check the value before you pass it."
                .to_owned(),
        ),
    };
    let label = if what == "`mixed`" {
        "this is `mixed`, and text in it is `tainted`".to_owned()
    } else {
        format!("this value is {what}")
    };
    env.diags.report(
        Diagnostic::error(
            code::E_QUALIFIED_VALUE_WITHOUT_PARAMETER_TYPE,
            format!("a {what} value cannot be passed {place}"),
        )
        .with_primary(span, label)
        .with_help(help),
    );
    true
}

/// `rule:security/secret-qualifier`'s container axis: a `secret` value may be
/// written into an array element or a shape field only where the position's own
/// type carries the qualifier.
///
/// Not one of the sinks above, and the difference is the whole of why it exists
/// — a sink refuses a value about to be *disclosed*, and this refuses one about
/// to be *stored somewhere the qualifier stops being visible*. The two
/// containers lose it at different moments and the same test answers both.
/// [`check_array_literal`](super::literals::check_array_literal) joins no
/// element types, so `[$secret]` placed at an `array<mixed>` drops the bit at
/// the bracket; [`check_anon_object`](super::literals::check_anon_object)
/// infers a field type and *keeps* it, so `{ token: $secret }` drops it one step
/// later, where the literal meets a field declared wider. Asking the position
/// what it carries covers both, and accepts the spellings that keep it:
/// `array<secret string>` and `{ token: secret string }` are ordinary types the
/// grammar already writes, and a value read back out of either is still
/// `secret`.
///
/// **An argument list steps aside**, through [`Env::in_call_argument`].
/// `rule:security/secret-sinks-refuse` names two positions a credential
/// legitimately reaches — a bound database parameter and an outbound
/// request — and each of them is written as an `array<mixed>`
/// argument, so refusing there would make the qualifier unusable for its own
/// purpose. What an argument owes is that rule's sinks, above. The value is
/// noted on [`Env::secret_in_arguments`] instead, because a statement call
/// whose bound values hold a `secret` leaves the server's text off its error
/// (`rule:core-classes/db-error`), and the literal's own type may no longer
/// show the qualifier.
///
/// A `placed` of `None` is a position with no declared type at all, and only
/// an array element reaches it: a field with no declared shape above it is not
/// asked, its literal's own inferred type being where the qualifier goes next.
///
/// The `placed` type is asked with [`contains_secret`] rather than
/// [`is_secret`], so an `array<array<secret string>>` keeps its inner element
/// and a union spelling one arm `secret` is a position that carries it. A
/// position that already reported its own mismatch is not asked at all — the
/// caller guards on the diagnostic count, the way
/// [`check_spread_element`](super::literals::check_spread_element) does, so
/// `array<string> $a = [$secret];` stays the one `E0401` it has always been.
pub(crate) fn reject_secret_into_container(
    value: &Expr,
    value_ty: TypeId,
    placed: Option<TypeId>,
    position: &str,
    env: &mut Env<'_>,
) {
    if !contains_secret(value_ty, env.interner) {
        return;
    }
    if env.in_call_argument {
        env.secret_in_arguments = true;
        return;
    }
    if placed.is_some_and(|ty| contains_secret(ty, env.interner)) {
        return;
    }
    let holds = match placed {
        Some(ty) => format!("`{}` keeps no qualifier", env.interner.describe(ty)),
        None => "no element type is declared here, so this holds `mixed`".to_owned(),
    };
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_INTO_CONTAINER,
            format!("a `secret` value cannot be stored in {position}: {holds}"),
        )
        .with_primary(value.span, "this value is `secret`")
        .with_help(
            "declare the container as secret too: `array<secret string>` for an element, or \
             `{ name: secret string }` for a field. Or reveal the value with \
             `Core\\Secret::reveal(..., \"reason\")`. A database parameter, a process argument \
             and an outgoing request take a `secret` argument directly",
        ),
    );
}

/// [`reject_secret_into_container`] at the other spelling of the same write:
/// `$a["k"] = $secret`, where the element type is the assignment's own target
/// type and there is no literal to read a position off.
///
/// Scoped to a subscript target, which is `rule:security/secret-qualifier`'s
/// container axis; a property is the *declared* end of
/// `rule:errors/record-transformations`'s redaction row and answers for itself.
/// Reached from the plain `=` and from a compound one alike, because `.=` over
/// a `secret` operand produces a `secret` result
/// (`rule:security/secret-propagation`) and a refusal one character wide is not
/// a refusal.
pub(crate) fn reject_secret_element_write(
    target: &Expr,
    target_ty: TypeId,
    value: &Expr,
    value_ty: TypeId,
    env: &mut Env<'_>,
) {
    if !matches!(target.unparenthesized().kind, ExprKind::Index { .. }) {
        return;
    }
    reject_secret_into_container(value, value_ty, Some(target_ty), "an array element", env);
}

/// `rule:security/secret-sinks-refuse`'s serialiser sink: `Core\Json::encode` refuses a `secret`
/// anywhere in the value it is handed.
///
/// A call-site rule rather than a parameter type, exactly as
/// [`reject_secret_debug_argument`] is — `encode` declares `mixed`, which a
/// `secret string` satisfies. What it adds over that one is [`contains_secret`]
/// rather than [`is_secret`]: an encoded document is written *through* its
/// composites, so the array literal holding one credential beside four public
/// fields is the shape this exists for, and refusing only a bare `secret`
/// argument would leave the common spelling open.
///
/// A literal written at the call keeps a `secret` element on its own type
/// ([`check_array_literal`](super::literals::check_array_literal) gives it
/// `array<secret mixed>` in an argument), so `[$token]`, `['k' => $token]`
/// and `['k' => "Bearer " . $token]` are refused here too. A literal built
/// one statement earlier is refused where its element is written
/// ([`reject_secret_into_container`]).
///
/// The way out is written at the field rather than at the call —
/// `Core\Secret::reveal(..., "reason")` on the one value that must travel — so
/// the rest of the document stays covered by the rule. That is
/// `rule:security/secret-sinks-refuse`'s own sentence, and it is why this help does not read like
/// [`reject_secret_debug_argument`]'s.
pub(crate) fn reject_secret_encoded_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Json" || member != "encode" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for (arg, &ty) in list.iter().zip(arg_types) {
        if !contains_secret(ty, env.interner) {
            continue;
        }
        env.diags.report(
            Diagnostic::error(
                code::E_SECRET_ENCODED,
                "a `secret`-qualified value cannot be passed to `Core\\Json::encode`; an \
                 encoded document is on its way to a response, a log or a queue, and none \
                 of those is the credential being used",
            )
            .with_primary(arg.value.span, "secret value encoded here")
            .with_help(
                "reveal the one field that must travel with \
                 `Core\\Secret::reveal(..., \"reason\")`, written at that field rather than \
                 at the call, so the rest of the value stays covered",
            ),
        );
    }
}

/// The `Core` classes whose `mixed` parameters take a `secret` value: a bound
/// database parameter and a directory attribute are where a credential is used,
/// `Core\Reflect` checks each value at run time, and `Core\Test` has its own
/// roster (`crate::testing::reject_secret_assertion_argument`).
const TAKES_SECRET_MIXED: &[&str] = &[
    r"Core\Db",
    r"Core\Db\Connection",
    r"Core\Db\Transaction",
    r"Core\Ldap\Change",
    r"Core\Ldap\Connection",
    r"Core\Reflect",
    r"Core\Reflect\ClassInfo",
    r"Core\Test",
];

/// `rule:security/secret-sinks-refuse` at every `Core` member with a `mixed`
/// parameter and no refusal of its own, such as `Core\Response::sendJson` and
/// `Core\Str::format`. `mixed` does not keep the `secret` mark, so the value
/// would come back, or go out, as plain text.
///
/// A member is refused unless [`TAKES_SECRET_MIXED`] has its class, so a new
/// member fails closed. The caller asks this last and only when the call has no
/// other error, so one mistake is reported once.
pub(crate) fn reject_secret_mixed_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    sig: &MethodSig,
    env: &mut Env<'_>,
) {
    if !qname.is_core() || TAKES_SECRET_MIXED.contains(&qname.as_str()) {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    let prints_choices = qname.as_str() == r"Core\Cli"
        && matches!(member, "select" | "selectMany")
        && !list.iter().any(|arg| {
            matches!(&arg.value.kind, ExprKind::AnonObject(fields) if fields.iter().any(|field| {
                span_text(env.src, field.name).trim().trim_end_matches(':').trim() == "labels"
            }))
        });
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        if !contains_secret(ty, env.interner) {
            continue;
        }
        let loses_the_mark = match slot {
            // `choices` is `array<T>`, which keeps the mark, and the menu
            // prints each choice where no `labels` gives another text.
            ArgSlot::Param(1) if prints_choices => true,
            ArgSlot::Param(index) => sig
                .params
                .get(index)
                .is_some_and(|&want| mixed_admitting_secret(want, env.interner) != want),
            ArgSlot::Spread(_) => true,
            ArgSlot::Unresolved => false,
        };
        if !loses_the_mark {
            continue;
        }
        env.diags.report(
            Diagnostic::error(
                code::E_SECRET_ENCODED,
                format!(
                    "a `secret` value cannot be passed to `{}::{member}`; this parameter does \
                     not keep the `secret` mark",
                    qname.as_str()
                ),
            )
            .with_primary(arg.value.span, "secret value passed here")
            .with_help(
                "join text with `.` to keep the mark, or write \
                 `Core\\Secret::reveal(..., \"reason\")` around the one value that must be plain",
            ),
        );
    }
}

/// `rule:security/secret-comparison-is-constant-time` at the `Core\Arr`
/// members that search by value. Each compares its entries with the ordinary
/// equality, which stops at the first byte that differs, and an `array<T>` has
/// no mark at run time to pick the other one by.
///
/// `difference` and `intersection` with a `by` compare what `by` returns, so
/// they are refused only where that is a `secret`. With a `comparator` the
/// program's own function compares. `unique` is not refused: it compares a
/// program's entries with each other through a hash with a random key.
///
/// An object is compared by its address, so [`carries_secret`] is asked and not
/// [`contains_secret`].
pub(crate) fn reject_secret_searched_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Arr" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    match member {
        "contains" | "keyOf" => {}
        "difference" | "intersection" => {
            let option = |wanted: &str| {
                list.iter().find_map(|arg| match &arg.value.kind {
                    ExprKind::AnonObject(fields) => fields.iter().find(|field| {
                        let name = span_text(env.src, field.name).trim();
                        name.trim_end_matches(':').trim() == wanted
                    }),
                    _ => None,
                })
            };
            let by_plain =
                option("by").is_some_and(|field| !env.secret_options.contains(&field.value.span));
            if by_plain || option("comparator").is_some() {
                return;
            }
        }
        _ => return,
    }
    let Some((arg, _)) = list
        .iter()
        .zip(arg_types)
        .find(|&(_, &ty)| carries_secret(ty, env.interner))
    else {
        return;
    };
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_SEARCHED,
            format!(
                "`Core\\Arr::{member}` cannot compare `secret` values; the time of the search \
                 shows how much of a value is right"
            ),
        )
        .with_primary(arg.value.span, "these values are `secret`")
        .with_help(
            "compare each value with `==`, which takes the same time for every `secret`: \
             `Core\\Arr::any($keys, fn(secret string $key) => $key == $given)`",
        ),
    );
}

/// `rule:security/taint-propagation`'s encoders: `Core\Json::encode` and
/// `Core\Serialize::encode` write every string of the value they walk into
/// their result — JSON escaping leaves a `'` where it was, and the closed
/// format rebuilds every object `decode` meets. So the result is `tainted`
/// when the argument that filled the value parameter carries outside text
/// anywhere, and plain when it provably does not.
///
/// `Core\Str::format` and `Core\Bytes::pack` are encoders too: each writes
/// its variadic arguments into the result, under a template that is a sink.
/// So a `%s` filled from a request taints the formatted string.
///
/// A call-site rule for [`reject_secret_encoded_argument`]'s reason: the
/// member declares `mixed`, which a tainted value satisfies, so the argument's
/// own type is visible here and nowhere below. An array literal written at the
/// call is read element by element ([`written_outside_text`]), because its
/// type is `array<mixed>` whatever it holds, and the round trip of a literal
/// the program wrote is the common case.
///
/// `Core\Json::encodeEach` is `encode` one item at a time, so its pieces are
/// judged as `encode`'s text is. Its argument is a walk, and what it encodes is
/// the walk's element, so a generator or a `Core` walk is judged by the element
/// its `foreach` gives. The answer taints the pieces' type argument
/// (`nvs_stdlib::registry::CELL_CLASSES`).
pub(crate) fn encodes_outside_text(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    slots: &[ArgSlot],
    arg_types: &[TypeId],
    scope: &LocalScope,
    env: &mut Env<'_>,
) -> bool {
    // The parameters whose values the member writes into its result: the first
    // of an encoder, and every argument after the template of a formatter,
    // which a positional call places at its own index.
    let walked: fn(usize) -> bool = match (qname.as_str(), member) {
        (r"Core\Json" | r"Core\Serialize", "encode") | (r"Core\Json", "encodeEach") => |at| at == 0,
        (r"Core\Str", "format") | (r"Core\Bytes", "pack") => |at| at >= 1,
        _ => return false,
    };
    let each = member == "encodeEach";
    let mut seen = FxHashSet::default();
    let CallArgs::List(list) = args else {
        return arg_types.iter().any(|&ty| {
            let element = each.then(|| super::args::walk_element(ty, env)).flatten();
            let ty = element.unwrap_or(ty);
            walks_outside_text(ty, &mut seen, env)
        });
    };
    list.iter()
        .zip(slots)
        .zip(arg_types)
        .any(|((arg, &slot), &ty)| {
            if !matches!(slot, ArgSlot::Param(at) | ArgSlot::Spread(at) if walked(at)) {
                return false;
            }
            match each.then(|| super::args::walk_element(ty, env)).flatten() {
                Some(element) => walks_outside_text(element, &mut seen, env),
                None => written_outside_text(&arg.value, ty, scope, &mut seen, env),
            }
        })
}

/// Whether a call through a method reference to `owner::member` can give outside
/// text back as plain text, so the reference's return type is
/// [`contagious_result`]'s (`rule:security/taint-propagation`).
///
/// A direct call reads the types of its arguments. A call through a `callable`
/// has only the reference's type, so the question is asked of the types the
/// parameters are declared at. A parameter that is `mixed` takes a `tainted`
/// value with no refusal, so `Core\Json::encode` is
/// `callable(mixed): tainted string`. A `string` parameter refuses such a value,
/// so `Core\Str::trim` stays `callable(string): string`. `params` are the
/// parameters the reference forwards.
pub(crate) fn reference_gives_outside_text(
    owner: &QName,
    member: &str,
    sig: &MethodSig,
    params: &[TypeId],
    scope: &LocalScope,
    env: &mut Env<'_>,
) -> bool {
    let carried = params.iter().enumerate().any(|(index, &ty)| {
        matches!(sig.qual_at(index), Some(Qual::Contagious | Qual::Reveal))
            && may_carry_outside_text(ty, env.interner)
    });
    carried || encodes_outside_text(owner, member, &CallArgs::MethodRef, &[], params, scope, env)
}

/// `rule:security/secret-propagation`: a member that an `extend` block adds to a
/// generic `Core` type cannot be used on a value with a `secret` type argument,
/// such as a `Core\ObjectMap<User, secret string>`.
///
/// The block's body is compiled once, and a value there has the type `V`. So
/// the body could print it, log it or give it back as a `string`, and nothing in
/// the body shows that one caller's `V` is `secret`. `tainted` needs no such
/// refusal, because text out of a `V` is always `tainted`
/// ([`carries_unchecked`]). Treating it as `secret` as well would refuse
/// `echo $v` in every block.
///
/// `receiver` is the value's type. A class of the program that implements a
/// generic interface has the `secret` in its `implements` clause, and a block on
/// that interface reads the same values. Returns `true` when it refused.
pub(crate) fn reject_secret_at_added_member(
    receiver: TypeId,
    block: &QName,
    span: Span,
    env: &mut Env<'_>,
) -> bool {
    let Some(target) = env
        .signatures
        .get(block)
        .and_then(|sig| sig.added_to.clone())
    else {
        return false;
    };
    let implemented = || {
        let generic = target.is_reserved_global_interface()
            && nvs_hir::interfaces::type_params(target.short_name()).is_some();
        let Ty::Class(class, _) = env.interner.get(receiver) else {
            return false;
        };
        generic
            && crate::above::find_in_ancestors(class, env.signatures, env.graph, |above| {
                env.signatures
                    .get(above)?
                    .implements
                    .iter()
                    .any(|(_, args)| args.iter().any(|&arg| contains_secret(arg, env.interner)))
                    .then_some(())
            })
            .is_some()
    };
    if !contains_secret(receiver, env.interner) && !implemented() {
        return false;
    }
    let described = env.interner.describe(receiver);
    report_secret_at_added_member(&described, span, env);
    true
}

/// [`reject_secret_at_added_member`] for the arguments of a static method that
/// a block adds. It has no receiver, so an argument gives the type variable its
/// type. `declared` is the method's signature with its type variables in it.
pub(crate) fn reject_secret_at_added_static(
    declared: &MethodSig,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    for ((arg, &ty), &slot) in super::args::call_list(args)
        .iter()
        .zip(arg_types)
        .zip(slots)
    {
        let (ArgSlot::Param(index) | ArgSlot::Spread(index)) = slot else {
            continue;
        };
        let open = declared
            .params
            .get(index)
            .is_some_and(|&want| crate::generics::mentions_type_var(want, env.interner));
        if open && contains_secret(ty, env.interner) {
            let described = env.interner.describe(ty);
            report_secret_at_added_member(&described, arg.value.span, env);
        }
    }
}

/// The one diagnostic of [`reject_secret_at_added_member`] and
/// [`reject_secret_at_added_static`].
fn report_secret_at_added_member(described: &str, span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_QUALIFIED_VALUE_WITHOUT_PARAMETER_TYPE,
            format!("a method or property of an `extend` block cannot be used with `{described}`"),
        )
        .with_primary(span, "this contains a `secret` value")
        .with_help(format!(
            "The code in the block works for every type, so it does not know that the value is \
             `secret` and could print it. Write a static method in a class of your own, with a \
             parameter of the type `{described}`."
        )),
    );
}

/// Whether a written-class member that converts the array it is handed was
/// handed one that carries outside text — the question
/// [`crate::derive::reads_a_peers_octets`] answers by the owner alone for the
/// members that read the request themselves.
///
/// `Core\Arr::shapeAs` is the one such member. Its subject is read the way an
/// encoder reads its argument: a decoded `array<mixed>`, `postArray`'s
/// `array<tainted string>` or a literal holding a tainted variable is outside
/// text, and an `array<string>` or a literal of the program's own values is
/// not. A literal is read element by element because its type is the
/// parameter's `array<mixed>` whatever it holds.
///
/// **A `tainted` argument is outside text at every door.** `Core\Json::decodeAs`
/// admits a `tainted string` document because its signature's
/// `contagious_return` is the class it builds (`crate::core_lib`'s
/// `decodes_a_document`), and this answer is what makes that admission sound:
/// the decode site it records asks every text field of the class to be
/// `tainted`, so the mark the argument carried reaches each field. A plain
/// document records no site, and its class keeps plain fields.
pub(crate) fn converts_outside_text(
    qname: &QName,
    args: &CallArgs,
    slots: &[ArgSlot],
    arg_types: &[TypeId],
    scope: &LocalScope,
    env: &mut Env<'_>,
) -> bool {
    let tainted_argument = slots.iter().zip(arg_types).any(|(slot, &ty)| {
        matches!(slot, ArgSlot::Param(_))
            && (carries_tainted(ty, env.interner) || walks_tainted(ty, env))
    });
    if tainted_argument {
        return true;
    }
    if qname.as_str() != r"Core\Arr" {
        return false;
    }
    let mut seen = FxHashSet::default();
    let CallArgs::List(list) = args else {
        return arg_types
            .iter()
            .any(|&ty| walks_outside_text(ty, &mut seen, env));
    };
    list.iter()
        .zip(slots)
        .zip(arg_types)
        .any(|((arg, &slot), &ty)| {
            matches!(slot, ArgSlot::Param(0) | ArgSlot::Spread(0))
                && written_outside_text(&arg.value, ty, scope, &mut seen, env)
        })
}

/// Whether a walk over `ty` gives `tainted` values. A class of the program that
/// implements `Iterator<tainted bytes>` has the mark in its `implements` clause
/// and in no type argument, so [`carries_tainted`] does not see it.
pub(crate) fn walks_tainted(ty: TypeId, env: &mut Env<'_>) -> bool {
    super::args::walk_element(ty, env).is_some_and(|element| carries_tainted(element, env.interner))
}

/// [`walks_outside_text`] for an argument as it is written: an array literal
/// or an anonymous object written inline is read one key and one value at a
/// time, and anything else by its type `ty`.
fn written_outside_text(
    at: &Expr,
    ty: TypeId,
    scope: &LocalScope,
    seen: &mut FxHashSet<(QName, Vec<TypeId>)>,
    env: &mut Env<'_>,
) -> bool {
    match &at.kind {
        ExprKind::Paren(inner) => written_outside_text(inner, ty, scope, seen, env),
        ExprKind::ArrayLiteral(_) | ExprKind::AnonObject(_) => {
            element_outside_text(at, scope, seen, env)
        }
        _ => walks_outside_text(ty, seen, env),
    }
}

/// One key or value of a literal [`written_outside_text`] reads. A scalar
/// literal, a string without interpolation and a constant are the program's
/// own text. A variable is read at the type the scope gives it. Any other
/// expression has no type left to read here, so it counts as outside text.
fn element_outside_text(
    at: &Expr,
    scope: &LocalScope,
    seen: &mut FxHashSet<(QName, Vec<TypeId>)>,
    env: &mut Env<'_>,
) -> bool {
    match &at.kind {
        ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Duration(_)
        | ExprKind::Str(_)
        | ExprKind::ConstFetch(_)
        | ExprKind::ClassConstAccess { .. } => false,
        ExprKind::Paren(inner) => element_outside_text(inner, scope, seen, env),
        ExprKind::ArrayLiteral(items) => items.iter().any(|item| {
            item.key
                .as_ref()
                .is_some_and(|key| element_outside_text(key, scope, seen, env))
                || element_outside_text(&item.value, scope, seen, env)
        }),
        ExprKind::AnonObject(fields) => fields
            .iter()
            .any(|field| element_outside_text(&field.value, scope, seen, env)),
        ExprKind::Variable(span) => {
            let name = strip_sigil(span_text(env.src, *span));
            match scope.narrowed_ty(name).or_else(|| scope.declared_ty(name)) {
                Some(ty) => walks_outside_text(ty, seen, env),
                None => true,
            }
        }
        _ => true,
    }
}

/// Whether a value of type `ty`, walked the way an encoder walks it, can
/// contain outside text: a `tainted` atom, or `mixed`, `object`, `iterable` or
/// an unresolved type parameter, whose text is unchecked
/// (`rule:security/taint-propagation`). It reaches every element, shape
/// field, union member and object property; an array's keys are judged by
/// its elements, as [`keys_from_outside`] judges them.
fn walks_outside_text(
    ty: TypeId,
    seen: &mut FxHashSet<(QName, Vec<TypeId>)>,
    env: &mut Env<'_>,
) -> bool {
    if is_tainted(ty, env.interner) {
        return true;
    }
    match env.interner.get(ty).clone() {
        // The error type is not `mixed` here, for [`carries_unchecked`]'s reason.
        Ty::Mixed | Ty::SecretMixed | Ty::Object | Ty::Iterable | Ty::TypeVar(_) => true,
        Ty::Array(_, Some(key)) if env.interner.is_outside_key(key) => true,
        Ty::Array(elem, _) => walks_outside_text(elem, seen, env),
        Ty::Shape(fields) => fields
            .iter()
            .any(|field| walks_outside_text(field.ty, seen, env)),
        Ty::CoreShape(shape) => shape
            .fields
            .iter()
            .any(|field| walks_outside_text(field.ty, seen, env)),
        Ty::Union(members) | Ty::Intersection(members) => members
            .iter()
            .any(|&member| walks_outside_text(member, seen, env)),
        // A `Core` instance has no property a program can reach, so its row
        // in the registry decides, through [`text_class`] below.
        Ty::Class(qname, args) if !qname.is_core() => {
            class_fields_outside(&qname, &args, seen, env)
        }
        _ => match text_class(ty, env.interner) {
            TextClass::Tainted => true,
            TextClass::Clean | TextClass::NoText => false,
            TextClass::Holds(children) => children
                .iter()
                .any(|&child| walks_outside_text(child, seen, env)),
        },
    }
}

/// [`walks_outside_text`] for an object: every property of every class the
/// value can be at run time, which is `qname` and each concrete class that
/// extends or implements it, with the properties each inherits. A property is
/// read at its declared type, and `qname`'s own type arguments are put in. A
/// class the program does not declare, such as a `Core` value class, has no
/// properties here and is clean.
fn class_fields_outside(
    qname: &QName,
    args: &[TypeId],
    seen: &mut FxHashSet<(QName, Vec<TypeId>)>,
    env: &mut Env<'_>,
) -> bool {
    let mut classes = crate::below::implementors(qname, env.signatures, env.graph);
    if classes.is_empty() {
        classes.push(qname.clone());
    }
    for class in classes {
        let mut owner = Some(class);
        while let Some(current) = owner {
            let own_args = if &current == qname {
                args.to_vec()
            } else {
                Vec::new()
            };
            if !seen.insert((current.clone(), own_args.clone())) {
                break;
            }
            env.signatures.record_properties(&current);
            let declared: Vec<TypeId> = env
                .signatures
                .get(&current)
                .map(|sig| sig.properties.values().copied().collect())
                .unwrap_or_default();
            for ty in declared {
                let ty = crate::generics::with_class_args(&current, &own_args, ty, env.interner);
                if walks_outside_text(ty, seen, env) {
                    return true;
                }
            }
            owner = env
                .graph
                .get(&current)
                .and_then(|links| links.extends.first().cloned());
        }
    }
    false
}

/// The same serialiser sink one member further on: `Core\Queue::push`'s
/// `arguments:` payload is encoded into a durable row that a *worker process*
/// decodes later, by the encoder [`reject_secret_encoded_argument`] refuses at
/// — `nvs_stdlib::queue`'s `payload_of` hands `crate::json::Encodable` to
/// `serde_json` — so it reports that bullet's code rather than one of its own.
/// `rule:security/secret-sinks-refuse` names a queue as one of the three places
/// an encoded document is on its way to, and this is the spelling where the
/// encode is inside the member rather than at a call the program wrote.
///
/// A call-site rule for every sibling's reason: `arguments` is declared `mixed`,
/// which takes a `secret` value at a `Core` option, so the written option is
/// the last place the qualifier is visible at all. It is also the one option
/// asked about, on [`is_fields_argument`]'s split — `queue` and `key` are
/// `string`s, which a `secret string` is not assignable to, and the other
/// three are an instant, a duration and a `uint`, so every one of them is
/// already refused by its own declared type and a second report here would
/// answer one mistake twice.
///
/// **The qualifier is read off [`Env::secret_options`]**, never off
/// `arg_types`: the bag arrives as the
/// [`Ty::CoreShape`](crate::ty::Ty::CoreShape) the *registry* declared, whose
/// `arguments` field is `mixed`, so nothing of the argument's own type survives on
/// the slot. The options check records each value whose own type carries
/// `secret`, and a literal written there keeps a `secret` element on its type
/// ([`check_array_literal`](super::literals::check_array_literal)), so a
/// composed payload is refused as a bare variable is.
pub(crate) fn reject_secret_enqueued_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Queue" || member != "push" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for (arg, &slot) in list.iter().zip(slots) {
        // Slot 1 is the bag in `nvs_stdlib::queue`'s row, and a bag is written
        // as an anonymous object or not written at all — a [`Ty::Shape`] is
        // never assignable to a [`Ty::CoreShape`], which is
        // [`super::args`]'s own fork — so there is no second spelling of the
        // payload for this walk to be missing.
        if slot != ArgSlot::Param(1) {
            continue;
        }
        let ExprKind::AnonObject(fields) = &arg.value.kind else {
            continue;
        };
        for field in fields {
            let is_arguments = span_text(env.src, field.name)
                .trim()
                .trim_end_matches(':')
                .trim()
                == "arguments";
            if is_arguments && env.secret_options.contains(&field.value.span) {
                report_secret_enqueued(field.value.span, env);
            }
        }
    }
}

/// [`reject_secret_enqueued_argument`]'s one diagnostic.
fn report_secret_enqueued(span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_ENCODED,
            "a `secret` value cannot be passed to `Core\\Queue::push`. The `arguments` payload is \
             stored in the jobs table, and a worker reads it later",
        )
        .with_primary(span, "secret value enqueued here")
        .with_help(
            "read the credential from configuration when the job runs. If one field must travel \
             with the job, reveal that field with `Core\\Secret::reveal(..., \"reason\")`",
        ),
    );
}

/// `rule:security/secret-sinks-refuse`'s log sink: `Core\Log::write` refuses a `secret` in its
/// `fields` bag — the opposite default from `tainted`, which `rule:security/sink-predicate`
/// explicitly wants recorded.
///
/// A call-site rule for [`reject_secret_encoded_argument`]'s reason and one
/// more that only this sink has: `fields` is declared `array<mixed>` **by
/// design**, and that rule says so in the bullet itself, so the parameter type is
/// not a thing to be fixed later — the written argument is where the qualifier
/// is, and nowhere below is. [`is_fields_argument`] owns why the other two
/// parameters are left to their own declared types.
///
/// **The element half is the literal's own type**, which is what the rule's
/// "including inside a `fields` array literal" asks for: a literal written as
/// an argument keeps a `secret` element as `array<secret mixed>`
/// ([`check_array_literal`](super::literals::check_array_literal)), so
/// `["token" => $t]` and `["token" => "Bearer " . $t]` both carry the
/// qualifier here.
pub(crate) fn reject_secret_logged_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Log" || member != "write" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for (index, (arg, &ty)) in list.iter().zip(arg_types).enumerate() {
        if !is_fields_argument(index, arg, env) {
            continue;
        }
        if contains_secret(ty, env.interner) {
            report_secret_logged(arg.value.span, env);
        }
    }
}

/// Whether this written argument is `Core\Log::write`'s `fields` bag — its
/// third parameter, or the one an `rule:core-api/shape-rules` R2 named argument spells `fields:`.
///
/// The rule is scoped to it rather than to the whole call because the *other*
/// two positions are already refused by their declared types: `message` is a
/// plain `string`, which a `secret string` is not assignable to, and `level`
/// is an enum. Reporting there as well would be two diagnostics for one
/// mistake, and the second would not say anything the first did not. That
/// split — an open type checked at the site, a closed one checked by the
/// signature — is `rule:security/secret-sinks-refuse`'s own, stated in the bullet this rule is.
fn is_fields_argument(index: usize, arg: &Arg, env: &Env<'_>) -> bool {
    match arg.name {
        Some(span) => span_text(env.src, span).trim_end_matches(':').trim() == "fields",
        None => index == 2,
    }
}

/// [`reject_secret_logged_argument`]'s one diagnostic.
fn report_secret_logged(span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_LOGGED,
            "a `secret`-qualified value cannot be written to a log record; a log is read by a \
             person and kept by a pipeline, so the value would be disclosed rather than used",
        )
        .with_primary(span, "secret value logged here")
        .with_help(
            "record something that identifies the credential instead — its key name, its \
             fingerprint — or, where the value itself is genuinely the record, reveal it with \
             `Core\\Secret::reveal(..., \"reason\")` at that field",
        ),
    );
}

/// `rule:security/secret-sinks-refuse`'s terminal-output sink: `echo` and `print` refuse a
/// `secret`-qualified operand, with **no `Core\Cli\Text` bypass**. Returns
/// whether it refused, so a caller can leave [`require_stringable`] unasked —
/// `secret bytes` is the one operand both would answer, and confidentiality
/// is the half to act on.
///
/// This is the one sink of that rule's list that is reached by a *statement* rather
/// than by a member, which is why it is checked here instead of falling out
/// of a parameter type: `Core\Cli::write` declares plain `string` and is
/// already refused by the assignability rule, and there is no signature
/// anywhere behind an `echo`.
///
/// **The operand is usually not the secret binding**, and the help is written
/// for that: interpolation and `.` spread the qualifier to their result (see
/// this module's own head), so `echo "Bearer $token"` arrives here as a
/// `secret string` whose span is the whole literal. That spreading is what
/// makes one check at the sink cover `rule:security/secret-sinks-refuse`'s *"`echo` and
/// interpolation"* both, rather than needing a rule per composition form.
///
/// The reach is wider than the word "terminal": `rule:tooling/echo-always-has-a-sink` sends a
/// scheduled script's, a job worker's, a `#[Test]` method's and a
/// `spawn script` isolate's output through this same sink, so what this
/// refuses is as often a credential landing in a CI log as one printed to a
/// tty. A tty-dependent version of the rule is not available — `rule:tooling/terminal-output-is-a-sink`
/// rejects tty-dependent behaviour outright.
///
/// `subject` is the message's opening words, naming the sink as a reader
/// would: "`echo`", "`print`", "an `html` template".
///
/// The operand is asked [`carries_secret`] and not [`is_secret`]: a
/// `?secret string` is a union, and `Core\Env::secret` and
/// `Core\Session::getSecret` answer one, so asking the atom alone printed it.
pub(crate) fn reject_secret_output(
    ty: TypeId,
    span: Span,
    subject: &str,
    env: &mut Env<'_>,
) -> bool {
    if !carries_secret(ty, env.interner) {
        return false;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_OUTPUT,
            format!("{subject} cannot print a `secret` value"),
        )
        .with_primary(span, "this value is `secret`")
        .with_help(
            "Output is read by people and saved in logs. To print the value anyway, call \
             `Core\\Secret::reveal($value, \"reason\")` first. Joining it into a longer \
             string does not help. The result is `secret` too.",
        ),
    );
    true
}

/// `rule:security/secret-sinks-refuse`'s cross-boundary sink: a `secret`-qualified value handed to
/// `rule:classes/graph-copy`'s graph copy.
///
/// **One check for both carriers**, which is how `rule:security/secret-sinks-refuse`
/// states the rule: it refuses the value at the one recursive graph-copy
/// operation `rule:classes/graph-copy` defines, for both its callers alike,
/// and draws no distinction between crossing to a live isolate and
/// externalizing to bytes.
/// `Core\Serialize::encode` is this function's caller; `spawn script`'s `arguments:`
/// is the other carrier and it reaches the same refusal through
/// [`reject_secret_crossing`], from `super::isolate::check_spawn_script`, rather
/// than growing a rule of its own. That shared tail is the whole reason this
/// reads the arguments and their types instead of the member's signature —
/// `arguments:` has no signature to read.
///
/// A call-site rule rather than a parameter type, exactly as
/// [`reject_secret_debug_argument`] is: `encode` declares `mixed`, which a
/// `secret string` satisfies, so the written argument is the last place the
/// qualifier is still visible.
///
/// **What this does not reach, and why that is not a gap.** A `secret`-typed
/// *property* of an object being copied is invisible from a call site — the
/// argument's static type is the class, not its storage — so the walk itself
/// refuses that one at run time (`nvs_runtime::graph`'s `field_is_secret`).
/// The two halves are the same rule read off the two things that can carry the
/// qualifier, which is why they share [`code::E_SECRET_CROSSES_A_BOUNDARY`]'s
/// reasoning without sharing a mechanism.
pub(crate) fn reject_secret_boundary_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Serialize" || member != "encode" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for (arg, &ty) in list.iter().zip(arg_types) {
        reject_secret_crossing(
            &arg.value,
            ty,
            "`Core\\Serialize::encode` writes it into bytes that outlive the request",
            None,
            env,
        );
    }
}

/// `rule:security/secret-sinks-refuse`'s refusal itself, with the carrier named
/// by the caller.
///
/// The sentence around `carrier` is the same for every caller on purpose: the
/// rule refuses the value **at the graph copy**, not at either carrier's own
/// surface, so a reader who has seen the message once at
/// `Core\Serialize::encode` recognizes it unchanged at `spawn script`. Only the
/// middle clause — where the copy goes and why the qualifier cannot follow it —
/// differs, and it is a clause rather than a whole message so the two cannot
/// drift into two different explanations of one rule.
///
/// The type is the *argument's* inferred type, never the parameter's: `encode`
/// declares `mixed` and `arguments:` declares nothing at all, so the written
/// expression is the last place the qualifier is still visible.
///
/// `instead` is the one carrier-specific clause the help gets, and it is
/// `Some` only where the language has a member that takes the secret and
/// carries it safely — `Core\Cache\Store::putSecret` is the first. A reveal is
/// always available and is what the rest of the help offers; where there is a
/// sealed door, naming it first is the difference between a rule and an
/// instruction.
pub(crate) fn reject_secret_crossing(
    at: &Expr,
    ty: TypeId,
    carrier: &str,
    instead: Option<&str>,
    env: &mut Env<'_>,
) {
    if !contains_secret(ty, env.interner) {
        return;
    }
    let reveal = "reveal it first with `Core\\Secret::reveal(..., \"reason\")`, at the call \
                  where the secret value is needed";
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_CROSSES_A_BOUNDARY,
            format!(
                "a `secret`-qualified value cannot cross a copy boundary; {carrier}, \
                 where nothing carries the qualifier that was protecting it"
            ),
        )
        .with_primary(at.span, "secret value copied out here")
        .with_help(instead.map_or_else(
            || reveal.to_owned(),
            |instead| format!("{instead}. Or {reveal}"),
        )),
    );
}

/// `rule:security/secret-does-not-cross-an-extension`: a `secret` value is
/// refused at every parameter of a loaded extension's method, whatever type
/// the manifest declared.
///
/// A `string` or `bytes` parameter already refuses one by its type, because
/// neither extension mark is [`Qual::Reveal`] (`crate::ext_lib`). A `mixed`
/// parameter, an array or a shape admits `secret string` by assignability, and
/// the host hands the guest its text. So an argument the parameter's type
/// admitted is asked here, deeply, with [`reject_secret_crossing`]'s code, and
/// one it refused has already been reported. A `...` spread is asked by its
/// array's type.
///
/// An array literal or an anonymous object written at `mixed` is inferred as
/// `mixed` entries, so its type no longer shows the qualifier. It is walked as
/// it is written, at every depth, and a variable in it is read at the type the
/// scope gives it ([`secret_written_in`]).
pub(crate) fn reject_secret_extension_argument(
    qname: &QName,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    sig: &MethodSig,
    scope: &LocalScope,
    env: &mut Env<'_>,
) {
    if !env
        .signatures
        .get(qname)
        .is_some_and(|class| class.extension)
    {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        let admitted = match slot {
            ArgSlot::Param(index) => sig.params.get(index).is_some_and(|&want| {
                let want = mixed_admitting_secret(want, env.interner);
                is_assignable(ty, want, env.interner, env.graph, env.signatures)
            }),
            ArgSlot::Spread(_) => true,
            ArgSlot::Unresolved => false,
        };
        if !admitted {
            continue;
        }
        let carrier = "an extension's code reads it outside the program";
        if contains_secret(ty, env.interner) {
            reject_secret_crossing(&arg.value, ty, carrier, None, env);
        } else if let Some((at, bound)) = secret_written_in(&arg.value, scope, env) {
            reject_secret_crossing(at, bound, carrier, None, env);
        }
    }
}

/// The first variable inside a literal written at `at` whose type in `scope`
/// contains `secret`, and that type. It walks every key and value of an array
/// literal and every field of an anonymous object, at any depth.
fn secret_written_in<'a>(
    at: &'a Expr,
    scope: &LocalScope,
    env: &Env<'_>,
) -> Option<(&'a Expr, TypeId)> {
    match &at.kind {
        ExprKind::Paren(inner) => secret_written_in(inner, scope, env),
        ExprKind::ArrayLiteral(items) => items.iter().find_map(|item| {
            item.key
                .as_ref()
                .and_then(|key| secret_written_in(key, scope, env))
                .or_else(|| secret_written_in(&item.value, scope, env))
        }),
        ExprKind::AnonObject(fields) => fields
            .iter()
            .find_map(|field| secret_written_in(&field.value, scope, env)),
        ExprKind::Variable(span) => {
            let name = strip_sigil(span_text(env.src, *span));
            let bound = scope
                .narrowed_ty(name)
                .or_else(|| scope.declared_ty(name))?;
            contains_secret(bound, env.interner).then_some((at, bound))
        }
        _ => None,
    }
}

/// Whether `qname::member` takes LDAP attribute names as the keys of an array.
pub(crate) fn takes_ldap_attribute_names(qname: &QName, member: &str) -> bool {
    member == "add" && qname.as_str() == r"Core\Ldap\Connection"
}

/// `rule:core-classes/ldap-filter-is-a-value`'s attribute names are a sink,
/// and `Core\Ldap\Connection::add` takes them as its `$attributes` array's
/// keys. A row cannot mark a key, so the parameter is `array<mixed>` and this
/// call-site rule refuses keys that can come from outside the program: a
/// visitor who chose them could write `objectClass` or `userAccountControl`.
///
/// An array literal is read one key at a time, the way
/// [`converts_outside_text`] reads one, so `["cn" => $name]` with a `tainted`
/// `$name` compiles: an attribute's values are data. A literal's key that is
/// neither a literal, a constant nor a variable counts as outside text, and so
/// does a spread item. Any other argument is judged by [`keys_from_outside`].
///
/// A method reference has no written argument to read, so `super::calls`
/// refuses one to this member.
pub(crate) fn reject_tainted_ldap_attribute_names(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    scope: &LocalScope,
    env: &mut Env<'_>,
) {
    if !takes_ldap_attribute_names(qname, member) {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    // Slot 1 is `$attributes` in `nvs_stdlib::ldap::registry`'s row, whose
    // parameters are `[CoreTy::Union(DN_OR_STRING), CoreTy::Array(&CoreTy::Mixed)]`.
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        if slot != ArgSlot::Param(1) {
            continue;
        }
        let mut seen = FxHashSet::default();
        let mut value = &arg.value;
        while let ExprKind::Paren(inner) = &value.kind {
            value = inner;
        }
        let outside: Vec<Span> = match &value.kind {
            ExprKind::ArrayLiteral(items) => items
                .iter()
                .filter_map(|item| match (&item.key, item.spread) {
                    (_, true) => Some(item.value.span),
                    (Some(key), false) => {
                        element_outside_text(key, scope, &mut seen, env).then_some(key.span)
                    }
                    (None, false) => None,
                })
                .collect(),
            _ if keys_from_outside(ty, env.interner) => vec![value.span],
            _ => Vec::new(),
        };
        for span in outside {
            report_tainted_ldap_attribute_name(span, env);
        }
    }
}

/// [`reject_tainted_ldap_attribute_names`]'s one diagnostic, at the key or
/// the argument whose names can come from outside the program.
fn report_tainted_ldap_attribute_name(span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_TYPE_MISMATCH,
            "an LDAP attribute name can come from outside the program",
        )
        .with_primary(span, "this attribute name may be `tainted`")
        .with_help(
            "The keys of `$attributes` are attribute names, and a visitor must not choose them. \
             Write each name as a string literal, such as `[\"cn\" => $name]`. The values may be \
             `tainted`. If the program chooses the name, put it in a `string` variable first.",
        ),
    );
}

/// `rule:concurrency/cross-request-state-is-explicit`'s store, which is
/// [`reject_secret_crossing`]'s fourth carrier: `Core\Cache\Store::put` copies
/// its value out of the request heap through `rule:classes/graph-copy`'s graph
/// copy, into a tier that outlives the request that wrote it.
///
/// **The one carrier with a door of its own.** `putSecret` takes the same
/// secret, seals it under a key ring and puts ciphertext in the tier, so what
/// this refusal points at is that member rather than a reveal — the sealed door
/// is the only door, and a program that reveals here to get past the check has
/// put a plaintext secret in a store instead of being told where the sealed one
/// goes.
///
/// A call-site rule rather than a parameter type, exactly as every sibling here
/// is one: `put` declares `mixed` for its value, which a `secret string`
/// satisfies, so the written argument is the last place the qualifier is still
/// visible. The value is found through its [`ArgSlot`] rather than by position,
/// because `value:` fills the parameter as surely as the second positional
/// argument does — and `$key` is not asked about, being text that reaches no
/// answer at all.
pub(crate) fn reject_secret_cached_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Cache\Store" || member != "put" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    // Slot 1 is `$value` in `nvs_stdlib::cache`'s row, whose parameters are
    // `[CoreTy::Text(Qual::Neutral), CoreTy::Mixed, CoreTy::Options(…)]`.
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        if slot != ArgSlot::Param(1) {
            continue;
        }
        reject_secret_crossing(
            &arg.value,
            ty,
            "`Core\\Cache\\Store::put` copies it into a tier that outlives the request",
            Some(
                "write `putSecret($key, $value, $ttl, $keys)` instead. It encrypts the value \
                 before it is stored",
            ),
            env,
        );
    }
}

/// `rule:http-server/a-session-holds-a-secret-only-sealed`'s record, which is
/// [`reject_secret_crossing`]'s fifth carrier: `Core\Session::setShortLived` and
/// `setLongLived` encode their value into the record this request writes back
/// to a store that outlives it.
///
/// **The second carrier with a door of its own**, and it names it exactly as
/// [`reject_secret_cached_argument`] names `putSecret`: each plain write's
/// sealed sibling of the same lifetime (`setShortLivedSecret`,
/// `setLongLivedSecret`) takes the same secret, seals it under a key ring and
/// writes ciphertext into the record, so a program that revealed here to get
/// past the check would have put a plaintext credential in a session store
/// rather than being told where the sealed one goes.
///
/// A call-site rule rather than a parameter type, exactly as every sibling here
/// is one: both writes declare `mixed` for their value, so the written argument
/// is the last place the qualifier is visible. The value is found through its
/// [`ArgSlot`] for [`reject_secret_published_argument`]'s reason, and `$key` is
/// not asked about, being text that reaches no answer at all.
pub(crate) fn reject_secret_session_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Session" {
        return;
    }
    let sealed = match member {
        "setShortLived" => "setShortLivedSecret",
        "setLongLived" => "setLongLivedSecret",
        _ => return,
    };
    let CallArgs::List(list) = args else {
        return;
    };
    let carrier = format!(
        "`Core\\Session::{member}` encodes it into the record this request writes back to a \
         store that outlives it"
    );
    let instead = format!(
        "write `{sealed}($key, $value, $keys)` instead. It encrypts the value before it is stored"
    );
    // Slot 1 is `$value` in `nvs_stdlib::session`'s rows, whose parameters are
    // `[CoreTy::Text(Qual::Neutral), CoreTy::Mixed]`.
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        if slot != ArgSlot::Param(1) {
            continue;
        }
        reject_secret_crossing(&arg.value, ty, &carrier, Some(&instead), env);
    }
}

/// `rule:core-classes/topic`'s bus, which is [`reject_secret_crossing`]'s third carrier:
/// `Core\Topic::publish` copies its value into every subscriber's own arena
/// through `rule:classes/graph-copy`'s graph copy, so "a `secret` may never be published" is
/// the disclosure `Core\Serialize::encode` and `spawn script`'s `arguments:` are
/// already refused for, and it reports the same code rather than one of its
/// own.
///
/// A call-site rule rather than a parameter type, exactly as every sibling
/// here is one: `publish` declares `mixed` for its value, which a
/// `secret string` satisfies, so the written argument is the last place the
/// qualifier is still visible.
///
/// **The topic is not asked about**, and that is not an omission: it is a
/// [`Qual::Sink`] parameter, so a qualified name is already an ordinary
/// mismatch there — `rule:core-classes/topic`'s own `tainted` refusal — and asking a second
/// time would report one error as two.
///
/// The value is found through its [`ArgSlot`] rather than by position, for
/// [`super::isolate::check_core_isolate_call`]'s reason: `value:` fills the
/// parameter as surely as the second positional argument does.
pub(crate) fn reject_secret_published_argument(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    if qname.as_str() != r"Core\Topic" || member != "publish" {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    // Slot 1 is `$value` in `nvs_stdlib::topic`'s row, whose parameters are
    // `[CoreTy::Text(Qual::Sink), CoreTy::Mixed]`.
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        if slot != ArgSlot::Param(1) {
            continue;
        }
        reject_secret_crossing(
            &arg.value,
            ty,
            "`Core\\Topic::publish` copies it into every subscriber's own arena, on this core \
             and on every other",
            None,
            env,
        );
    }
}

/// `rule:security/secret-sinks-refuse`'s fifth sink: a `secret` class constant reaching an attribute
/// payload, reported at the value where it is written.
///
/// The sink exists because of `rule:attributes/payload-is-a-compile-time-constant` rather than in spite of it. A payload admits only compile-time
/// constants — no variable, no call, no `new` — and a class constant is one of
/// the shapes it admits, so the storage class `rule:security/secret-qualifier`'s own values live in is
/// the *only* way a `secret` value could reach a payload at all. Every other
/// spelling is already refused for being computed, which is why this is one
/// check over one expression kind rather than a walk of its own.
///
/// It is the one sink whose qualifier is read off a table rather than off the
/// inferred type, and that is now a question of *when* rather than of whether:
/// a payload is checked over the written expression, where the class name has
/// no resolved [`nvs_hir::QName`] for [`crate::signatures::resolve_const`] to
/// be asked with. [`crate::consts::ConstTable`] is keyed by the same name this
/// walk resolves for itself, so the bit is read from there.
///
/// Two shapes it does not reach and neither is a gap in this rule: a `Core`
/// class's constant, which is the registry's own declaration and carries no
/// user qualifier, and a constant reached through a class expression that is
/// not statically known, which `resolve_class_expr` has already refused for
/// its own reasons.
pub(crate) fn reject_secret_attribute_constant(
    expr: &Expr,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> bool {
    let ExprKind::ClassConstAccess { class, name } = &expr.kind else {
        return false;
    };
    let Some(qname) = super::members::resolve_class(class, ctx, env) else {
        return false;
    };
    let constant = span_text(env.src, *name).to_owned();
    if !crate::consts::constant_contains_secret(&qname, &constant, env) {
        return false;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_SECRET_ATTRIBUTE_PAYLOAD,
            format!(
                "a `secret`-qualified class constant cannot appear in an attribute payload; \
                 `{qname}::{constant}` would be folded into the compiled unit's constant pool \
                 and handed back to anything that reads the attribute"
            ),
        )
        .with_primary(expr.span, "secret value written into metadata here")
        .with_help(
            "an attribute cannot contain a call, so `Core\\Secret::reveal` does not work here. \
             Read the secret when the program runs. Put only the name of where to read it in \
             the attribute",
        ),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `rule:core-api/a-member-takes-the-source-the-program-holds`'s carriers,
    /// asked as [`super::super::args::carries_contagion`] asks each argument
    /// that filled a contagious parameter.
    fn carries(name: &str, interner: &mut TypeInterner) -> bool {
        let ty = interner.class(QName::parse(name));
        carries_tainted(ty, interner)
    }

    /// `rule:testing/redeclaration-matrix`'s qualifier table: every
    /// [`ErasingPosition`] has a `secret` cell and a `tainted` cell in the file
    /// `bun nv soundness --write` writes for it. Each cell says which it is in
    /// a `// cell: <position> <qualifier>` comment.
    #[test]
    fn every_position_that_erases_a_type_has_its_soundness_cells() {
        // An exhaustive match, so a new variant fails to build until `ALL`
        // names it.
        for position in ErasingPosition::ALL {
            match position {
                ErasingPosition::TypeTest
                | ErasingPosition::Conversion
                | ErasingPosition::Widening
                | ErasingPosition::UntypedCall
                | ErasingPosition::ErasedWrite
                | ErasingPosition::ErasedRead
                | ErasingPosition::Key
                | ErasingPosition::KeyMakingMember
                | ErasingPosition::Reflection
                | ErasingPosition::GenericInstantiation => {}
            }
        }
        let dir = nvs_repo::path("tests/conformance/soundness");
        let mut missing = Vec::new();
        for position in ErasingPosition::ALL {
            let name = position.name();
            let path = dir.join(format!("qualifier-{name}.errors.nvst"));
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for qualifier in ["secret", "tainted"] {
                let cell = text.lines().any(|line| {
                    let mut words = line
                        .trim()
                        .strip_prefix("// cell:")
                        .unwrap_or("")
                        .split_whitespace();
                    words.next() == Some(name) && words.next() == Some(qualifier)
                });
                if !cell {
                    missing.push(format!(
                        "{name} has no `{qualifier}` cell in {}",
                        path.display()
                    ));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "run `bun nv soundness --write` after adding the row to its qualifier table:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn a_request_part_argument_carries_taint() {
        let mut interner = TypeInterner::new();
        assert!(carries(r"Core\Request\Part", &mut interner));
        assert!(carries(r"Core\Request\BodyStream", &mut interner));
        // A part's `content()` walks the same bytes, so it carries them too.
        assert!(carries(r"Core\Request\PartContent", &mut interner));
        // `?Part` and `Part|bytes` are as tainted as the part alone.
        let part = interner.class(QName::parse(r"Core\Request\Part"));
        let null = interner.null();
        let bytes = interner.bytes();
        let nullable = interner.make_union(vec![null, part]);
        let either = interner.make_union(vec![bytes, part]);
        assert!(carries_tainted(nullable, &interner));
        assert!(carries_tainted(either, &interner));
    }

    #[test]
    fn an_iterable_of_tainted_bytes_carries_taint() {
        let mut interner = TypeInterner::new();
        let tainted = interner.tainted_bytes();
        let plain = interner.bytes();
        for walk in [nvs_hir::interfaces::ITERABLE, nvs_hir::interfaces::ITERATOR] {
            let of_tainted = interner.generic_class(QName::parse(walk), vec![tainted]);
            let of_plain = interner.generic_class(QName::parse(walk), vec![plain]);
            assert!(
                carries_tainted(of_tainted, &interner),
                "{walk}<tainted bytes>"
            );
            assert!(!carries_tainted(of_plain, &interner), "{walk}<bytes>");
        }
        // An `array<tainted bytes>` already carried it, and still does.
        let chunks = interner.array(tainted);
        assert!(carries_tainted(chunks, &interner));
    }

    #[test]
    fn a_plain_file_argument_carries_no_taint() {
        let mut interner = TypeInterner::new();
        assert!(!carries(r"Core\IO\File", &mut interner));
        // A walk of a file's lines gives plain `string` lines.
        assert!(!carries(r"Core\IO\Lines", &mut interner));
        // A program's own class of the same short name is not a `Core` source.
        assert!(!carries(r"Shop\Part", &mut interner));
        // Every name on the roster is a registered `Core` class.
        for name in nvs_stdlib::registry::TAINTED_SOURCES {
            assert!(
                nvs_stdlib::registry::CLASSES
                    .iter()
                    .any(|class| class.name == *name),
                "{name} is not a registered Core class",
            );
        }
    }
}
