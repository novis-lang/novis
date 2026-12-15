//! `rule:programs/implementing`: `Core\Program::implementing<T>()`, answered
//! here rather than at run time.
//!
//! The sibling of [`crate::retrieval`], and the same pass shape for the same
//! reason: the question has an answer before the program starts, so the call
//! is **replaced** with it. What differs is that the answer is not a constant.
//! The rule expands the call to an array literal of `new` expressions — one per
//! non-abstract class in the program implementing `T`, sorted by
//! fully-qualified name — and a `new` allocates. So this records
//! [`ExprInfo::ProgramInstances`] — the list — where retrieval records
//! [`crate::expr_table::ExprInfo::CoreConst`], and `nvs-ir` emits the `new`s
//! and the array. The instances are therefore per-request like any other
//! object and nothing crosses an isolate boundary
//! (`rule:security/isolate-shares-nothing`).
//!
//! # The scan already happened
//!
//! Nothing here walks a directory. `nvs_hir::AutoloadMap::enumerate` names
//! every file the autoload roots declare a name in, `nvs_hir::requires` loads
//! them — and *only* for a program that writes this call, which is the rule's
//! opt-in: a program that calls no discovery member performs no scan at all —
//! and `nvs_hir::implementors` filters the resulting class graph. By the
//! time this pass runs, `Env::graph` holds every declaration the answer is
//! drawn from, so the whole of this module is a lookup and two refusals.
//!
//! The two refusals are each reported at the call: `T` must be an interface
//! or a class (`E0743`), and every class the enumeration would instantiate
//! needs a no-argument constructor (`E0744`). A constructor the call's site
//! cannot see is `E0471`, as a written `new` is. Their own `Code` doc comments
//! own why each is refused rather than worked around.
//!
//! `rule:programs/constructors`' `constructors<T, C>()` is the third member,
//! and the one that lifts the second refusal: it builds nothing, so it lists
//! the same classes with one callable each, and a constructor is refused only
//! where `C`'s parameters cannot call it (`E0839`), or where `C` is not a
//! callable returning `T` (`E0838`).

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::{QName, SymbolKind};
use nvs_syntax::ast::{CallArgs, ClassTarget, Expr, ExprKind, Type};

use crate::defaults::ConstArg;
use crate::expr::args::check_args_typed;
use crate::expr::calls::resolved_call;
use crate::expr::is_assignable;
use crate::expr::members::{check_method_visibility, class_qname_of, resolve_class};
use crate::expr_table::{ArgSlot, CreateSite, ExprInfo, FoundMatch, ResolvedCall};
use crate::locals::{Live, LocalScope};
use crate::retrieval::{fold_payload, matching, sites_for};
use crate::signatures::{resolve_method, resolve_method_ref, resolve_property};
use crate::ty::{ShapeField, Ty, TypeId};
use crate::{Ctx, Env};

/// The one class this pass answers for.
const OWNER: &str = r"Core\Program";

/// The joined enumeration, `rule:programs/implementing-with`'s member.
const WITH: &str = "implementingWith";

/// The typed constructors, `rule:programs/constructors`' member.
const CONSTRUCTORS: &str = "constructors";

/// The class query, `rule:programs/classes`' member.
const CLASSES: &str = "classes";

/// Whether `owner::member` is an enumeration — the same nominal test
/// [`crate::retrieval::is_retrieval`] makes, against a resolved [`QName`]
/// rather than against what the call site spelled. Four members answer:
/// `implementing`, expanded by [`expand`], `implementingWith`, expanded by
/// [`expand_with`], `constructors`, expanded by [`expand_constructors`], and
/// `classes`, expanded by [`expand_classes`].
pub(crate) fn is_enumeration(owner: &QName, member: &str) -> bool {
    owner.as_str() == OWNER && matches!(member, "implementing" | WITH | CONSTRUCTORS | CLASSES)
}

/// Whether `member` is the class query, which [`expand_classes`] answers with
/// a type of its own.
pub(crate) fn is_classes(member: &str) -> bool {
    member == CLASSES
}

/// Whether the call `label` names may leave out its type arguments.
/// `Core\Program::classes` takes zero, one or two: without `T` it lists every
/// class, and without `C` its `create()` takes no arguments.
pub(crate) fn optional_type_args(label: Option<(&QName, &str)>) -> bool {
    label.is_some_and(|(owner, member)| owner.as_str() == OWNER && member == CLASSES)
}

/// Whether `member` is the typed-constructor form, which
/// [`expand_constructors`] answers with a type of its own.
pub(crate) fn is_constructors(member: &str) -> bool {
    member == CONSTRUCTORS
}

/// Whether `member` is the joined form, which [`expand_with`] answers with a
/// type of its own rather than the registry row's.
pub(crate) fn is_joined(member: &str) -> bool {
    member == WITH
}

/// Resolves one enumeration and records its answer against the call's own
/// span, as the [`ExprInfo::ProgramInstances`] `nvs-ir` materializes the
/// array literal from.
///
/// Records nothing where the call is refused: a diagnostic has been reported,
/// and `nvs-ir` never reaches a unit that failed to check.
pub(crate) fn expand(
    call: &Expr,
    written: &[TypeId],
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let Some(want) = written.first().copied() else {
        // The type-argument count is `check_written_type_args`' refusal and
        // has already been made; a second one names the same mistake twice.
        return;
    };
    let Some(selector) = selector_of(call, "implementing", want, env) else {
        return;
    };
    let classes = crate::test_code::listed_implementors(&selector, env);
    let Some(ctors) = constructors_of(&classes, &selector, call, live, scope, ctx, env) else {
        return;
    };
    env.exprs
        .record(call.span, ExprInfo::ProgramInstances { classes, ctors });
}

/// The shape a row's `attribute` has. `static` in `T`'s fields names each
/// joined class (`rule:attributes/a-declaration-names-its-class-with-static`),
/// so `T` is lowered once per class, and the shapes are joined field by field:
/// each field's type is the union of that field's type on every class. Every
/// class's payload fits the joined shape. A declaration that names no `static`
/// lowers to one shape, which is `want`. The first lowering reported every
/// mistake in `T`, so a lowering here reports nothing.
fn joined_shape(
    want: TypeId,
    classes: &[QName],
    declared: Option<&Type>,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let Some(declared) = declared else {
        return want;
    };
    let mut shapes = Vec::with_capacity(classes.len());
    for class in classes {
        let before = env.diags.len();
        let binding = crate::lower::AttributeStatic::Class(class.clone());
        let shape = crate::lower::with_attribute_static(binding, env, |env| {
            crate::attributes::lower_retrieval_arg(declared, ctx, env)
        });
        env.diags.truncate(before);
        if !shapes.contains(&shape) {
            shapes.push(shape);
        }
    }
    let [first, rest @ ..] = shapes.as_slice() else {
        return want;
    };
    let Ty::Shape(fields) = env.interner.get(*first) else {
        return want;
    };
    let mut fields = fields.to_vec();
    for other in rest {
        let Ty::Shape(other) = env.interner.get(*other).clone() else {
            return want;
        };
        for (field, theirs) in fields.iter_mut().zip(other.iter()) {
            field.ty = env.interner.make_union([field.ty, theirs.ty]);
        }
    }
    env.interner.shape(fields)
}

/// `rule:programs/implementing-with`: [`expand`]'s list, joined with one
/// `rule:attributes/retrieval-folds-while-checking` retrieval per class, and
/// recorded as [`ExprInfo::ProgramInstancesWith`].
///
/// Per class the retrieval is exactly what `Core\Attributes::get<T>` would
/// answer for that class's own declaration of `$member`: the class itself for
/// an empty name, its method for a method name, its property or constructor
/// parameter otherwise — [`sites_for`]'s two rosters, joined the same way. A
/// name no class declares is `E0798` naming the class, and two matches on one
/// class are `E0728` naming it, both the retrieval's own codes for the same
/// mistakes. A `$member` that is not a string literal names no roster and
/// every row's `attribute` is `null`, as `get<T>`'s computed member folds.
///
/// Returns the call's type — `array<{ instance: I, attribute: ?T }>` over the
/// written arguments, with `T` joined over the classes by [`joined_shape`] —
/// because no registry row can state it: the row spells the shape for the
/// card, and its return type is not lowered for this member. `mixed` where the
/// call was refused.
pub(crate) fn expand_with(
    call: &Expr,
    (written, type_args): (&[TypeId], &[Type]),
    args: &CallArgs,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let (Some(want_selector), Some(want_shape)) =
        (written.first().copied(), written.get(1).copied())
    else {
        // The type-argument count is `check_written_type_args`' refusal.
        return env.interner.mixed();
    };
    let Some(selector) = selector_of(call, WITH, want_selector, env) else {
        return env.interner.mixed();
    };
    // `E1008` or the name's own error has been reported where `T` was lowered
    // ([`crate::attributes::lower_retrieval_arg`]).
    if env.interner.is_error(want_shape) || !matches!(env.interner.get(want_shape), Ty::Shape(_)) {
        return env.interner.mixed();
    }
    let Some(declared) = type_args
        .get(1)
        .and_then(|ty| crate::attributes::declaration_of(ty, ctx, env))
    else {
        return env.interner.mixed();
    };
    let member_arg = match args {
        CallArgs::List(list) => list.first().map(|arg| &arg.value),
        _ => None,
    };
    let member_name = member_arg.and_then(|value| match &value.kind {
        ExprKind::Str(span) => Some((
            value.span,
            crate::string_lit::cook_string_literal(env.src, *span),
        )),
        _ => None,
    });
    let computed_member = member_arg.is_some() && member_name.is_none();

    let classes = crate::test_code::listed_implementors(&selector, env);
    let Some(ctors) = constructors_of(&classes, &selector, call, live, scope, ctx, env) else {
        return env.interner.mixed();
    };
    let mut payloads = Vec::with_capacity(classes.len());
    for class in &classes {
        // Which of `sites_for`'s two rosters the name selects on *this* class:
        // a method's own sites, or the constructor's joined with a property's.
        let (method, property) = match &member_name {
            Some((_, name)) if !name.is_empty() => {
                if resolve_method_ref(class, name, env.signatures, env.graph).is_some() {
                    (name.clone(), None)
                } else if resolve_property(class, name, env.signatures, env.graph).is_some() {
                    ("constructor".to_owned(), Some(name.as_str()))
                } else {
                    let span = member_name.as_ref().map_or(call.span, |(span, _)| *span);
                    env.diags.report(
                        Diagnostic::error(
                            code::E_ATTRIBUTE_MEMBER_NOT_DECLARED,
                            format!(
                                "`Core\\Program::{WITH}` names `{name}`, which `{class}` does not \
                                 declare"
                            ),
                        )
                        .with_primary(span, "no method, parameter or property of that name")
                        .with_help(format!(
                            "the name is checked against every class that implements \
                             `{selector}`. Write a method or property that `{selector}` declares. \
                             Write an empty string for the attributes of the class itself"
                        )),
                    );
                    return env.interner.mixed();
                }
            }
            _ => ("constructor".to_owned(), None),
        };
        let sites = if computed_member {
            Vec::new()
        } else {
            sites_for(env, class, &method, property)
        };
        let matched = matching(&sites, &declared, env);
        let value = match matched.len() {
            0 => ConstArg::Null,
            1 => match fold_payload(matched[0], env) {
                Some(value) => value,
                None => return env.interner.mixed(),
            },
            count => {
                env.diags.report(
                    Diagnostic::error(
                        code::E_ATTRIBUTE_RETRIEVAL_AMBIGUOUS,
                        format!("`{class}::{method}` has {count} `{}` attributes", declared),
                    )
                    .with_primary(call.span, "each row's `attribute` holds at most one")
                    .with_help(format!(
                        "read `{class}` with `Core\\Attributes::all<T>(…)`, which returns every one"
                    )),
                );
                return env.interner.mixed();
            }
        };
        payloads.push(value);
    }
    let joined = joined_shape(want_shape, &classes, type_args.get(1), ctx, env);
    let null = env.interner.null();
    let attribute = env.interner.make_union([joined, null]);
    env.exprs.record(
        call.span,
        ExprInfo::ProgramInstancesWith {
            classes,
            ctors,
            payloads,
        },
    );
    let row = env.interner.shape(vec![
        ShapeField {
            name: "instance".to_owned(),
            ty: want_selector,
            required: true,
        },
        ShapeField {
            name: "attribute".to_owned(),
            ty: attribute,
            required: true,
        },
    ]);
    env.interner.array(row)
}

/// `rule:programs/constructors`: [`expand`]'s list, each class beside the
/// constructor its `make` callable calls, recorded as
/// [`ExprInfo::ProgramConstructors`].
///
/// `C` must be a `callable(...)` type naming its parameters, with a return
/// type a `T` is assignable to — anything else is `E0838`. Each listed class
/// is then checked as `fn(<C's parameters>): T => new Class(<the same
/// arguments>)` would be at the call: the constructor visible here, every
/// parameter of `C` assignable to the constructor's parameter at its place,
/// and every constructor parameter past them defaulted. A class that fails is
/// `E0839` naming it, with the reason as a note, and every such class is
/// reported before the call is refused.
///
/// Returns `array<{ class: string, make: C }>`, refused or not, so a refusal is
/// reported once rather than again by whatever reads the answer. The
/// callables' own signature, `callable(<C's parameters>): T`, is recorded
/// against the call's span so a `$f is callable(...)` test sees the classes
/// `nvs-ir` builds for them.
pub(crate) fn expand_constructors(
    call: &Expr,
    written: &[TypeId],
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let (Some(want), Some(maker)) = (written.first().copied(), written.get(1).copied()) else {
        // The type-argument count is `check_written_type_args`' refusal.
        return env.interner.mixed();
    };
    let text = env.interner.string();
    let row = env.interner.shape(vec![
        ShapeField {
            name: "class".to_owned(),
            ty: text,
            required: true,
        },
        ShapeField {
            name: "make".to_owned(),
            ty: maker,
            required: true,
        },
    ]);
    let answer = env.interner.array(row);
    let Some(selector) = selector_of(call, CONSTRUCTORS, want, env) else {
        return answer;
    };
    let shape = match env.interner.get(maker) {
        Ty::CallableSig { params, ret } => Some((params.clone(), *ret)),
        _ => None,
    };
    let params = match shape {
        Some((params, ret))
            if is_assignable(want, ret, env.interner, env.graph, env.signatures) =>
        {
            params
        }
        _ => {
            let found = env.interner.describe(maker);
            env.diags.report(
                Diagnostic::error(
                    code::E_PROGRAM_CONSTRUCTORS_TYPE_ARG_NOT_A_MAKER,
                    format!(
                        "`Core\\Program::{CONSTRUCTORS}` needs a `callable(...)` type returning \
                         `{selector}`, and `{found}` is not one"
                    ),
                )
                .with_primary(call.span, format!("`{found}` written here"))
                .with_help(format!(
                    "each row's `make` takes the parameters of this type and returns a new \
                     `{selector}`. Write it as `callable(<the constructor's parameters>): {selector}`"
                )),
            );
            return answer;
        }
    };

    // A parameter type that did not resolve has reported already, and no
    // constructor can be judged against it (`rule:types/one-mistake-reports-once`).
    if params.iter().any(|&param| env.interner.is_error(param)) {
        return answer;
    }
    let classes = crate::test_code::listed_implementors(&selector, env);
    let mut ctors = Vec::with_capacity(classes.len());
    let mut refused = false;
    for class in &classes {
        match constructor_fitting(class, &params, maker, call, ctx, env) {
            Ok(ctor) => ctors.push(ctor),
            Err(reason) => {
                let shown = env.interner.describe(maker);
                env.diags.report(
                    Diagnostic::error(
                        code::E_PROGRAM_CONSTRUCTOR_DOES_NOT_FIT,
                        format!(
                            "`{class}`'s constructor cannot be called with `{shown}`'s parameters"
                        ),
                    )
                    .with_primary(
                        call.span,
                        format!("this lists `{class}`, which is a `{selector}`"),
                    )
                    .with_note(reason)
                    .with_help(format!(
                        "each row's `make` works like `fn(<{shown}'s parameters>): {selector} => \
                         new {class}(<the same arguments>)`. Change the constructor of `{class}`, \
                         or the parameters of `{shown}`",
                    )),
                );
                refused = true;
            }
        }
    }
    if refused {
        return answer;
    }
    env.exprs.record(
        call.span,
        ExprInfo::ProgramConstructors {
            classes,
            ctors,
            params: params.to_vec(),
        },
    );
    let made = env.interner.callable_sig_shared(params, want);
    env.exprs.record_callable_value(call.span, made);
    answer
}

/// One filter of `classes`' options bag, read off the call as the literal it
/// must be ([`read_filters`]).
#[derive(Default)]
struct Filters {
    /// `hasMethod`: a method the class declares or inherits.
    has_method: Option<String>,
    /// `declares`: a method the class itself declares.
    declares: Option<String>,
    /// `withAttribute`: the declaration, and its payload's shape type.
    with_attribute: Option<(QName, TypeId)>,
    /// `inNamespace`, with no leading `\`.
    in_namespace: Option<String>,
    /// `alsoIs`: each type every listed class also is.
    also_is: Vec<QName>,
}

/// `rule:programs/classes`: the query, answered while compiling and recorded
/// as [`ExprInfo::ProgramClasses`].
///
/// The list is [`crate::test_code::listed_implementors`]' for a written `T`,
/// and [`crate::test_code::listed_classes`]' without one. Each filter of the
/// options bag then keeps only the classes it matches, so the order stays the
/// full class name's. A filter value that is not a non-empty literal is
/// `E1027`, `T` and each `alsoIs` entry is an interface or a class (`E0743`),
/// `withAttribute` names an attribute declaration (`E1008`) that may be written
/// on a class, a method or a property (`E1029`), and a written `C` is a
/// callable returning `T` (`E0838`). Every filter is read and reported before
/// the call is refused.
///
/// `create()` is checked here against every listed class, as
/// `new Class(<C's arguments>)` would be at the query: a constructor this call
/// cannot see is `E0471`, and one a written `C` cannot call is `E0839`. Without
/// a written `C`, a constructor that needs arguments is reported at each
/// `create()` call instead ([`check_creates`]), so a query that never creates
/// lists such a class freely.
///
/// Returns `array<Core\Program\FoundClass<T, C, A>>`: `T` is `object`
/// without a written one, `C` is `callable(): T` without a written one, and
/// `A` is the payload's shape with `withAttribute` and `null` without it. No
/// registry row can state that type, as for [`expand_with`]. `mixed` where the
/// call was refused.
pub(crate) fn expand_classes(
    call: &Expr,
    written: &[TypeId],
    args: &CallArgs,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    // `selector` is `None` without a written `T`, and `Some(None)` where the
    // written one was refused.
    let (row, selector) = match written.first().copied() {
        Some(want) => (want, Some(selector_of(call, CLASSES, want, env))),
        None => (env.interner.object(), None),
    };
    let mut refused = matches!(selector, Some(None));
    let written_maker = written.get(1).copied();
    let maker = match written_maker {
        Some(maker) => {
            if !refused && !returns(maker, row, call, env) {
                refused = true;
            }
            maker
        }
        None => env.interner.callable_sig(Vec::new(), row),
    };
    let Some(filters) = read_filters(args, ctx, env) else {
        return env.interner.mixed();
    };
    let mut classes = match (&selector, refused) {
        (_, true) | (Some(None), _) => return env.interner.mixed(),
        (Some(Some(selector)), false) => crate::test_code::listed_implementors(selector, env),
        (None, false) => crate::test_code::listed_classes(env),
    };
    classes.retain(|class| filters.keeps(class, env));
    let mut matches = Vec::new();
    if let Some((declared, _)) = &filters.with_attribute {
        let mut kept = Vec::with_capacity(classes.len());
        for class in classes {
            let places = crate::retrieval::places_on_class(&class, declared, env);
            if places.is_empty() {
                continue;
            }
            let mut found = Vec::with_capacity(places.len());
            for place in places {
                // `E0731` has been reported for a payload with no constant form.
                let Some(payload) = fold_payload(place.site, env) else {
                    refused = true;
                    continue;
                };
                found.push(FoundMatch {
                    member: place.member,
                    target: place.target,
                    payload,
                });
            }
            kept.push(class);
            matches.push(found);
        }
        classes = kept;
    }
    let params: std::sync::Arc<[TypeId]> = match env.interner.get(maker) {
        Ty::CallableSig { params, .. } => params.clone(),
        _ => std::sync::Arc::from(Vec::new()),
    };
    // A parameter type that did not resolve has reported already, and no
    // constructor can be judged against it (`rule:types/one-mistake-reports-once`).
    if params.iter().any(|&param| env.interner.is_error(param)) {
        return env.interner.mixed();
    }
    let mut ctors = Vec::with_capacity(classes.len());
    let mut needs = Vec::new();
    let mut makers = Vec::with_capacity(classes.len());
    for class in &classes {
        match fit_listed(
            class,
            &params,
            maker,
            written_maker.is_some(),
            call,
            ctx,
            env,
        ) {
            Fit::Calls(ctor) => {
                let ctor = ctor.map(|ctor| *ctor);
                makers.push(crate::expr_table::FoundMaker {
                    class: class.clone(),
                    params: params.clone(),
                    ctor: ctor.clone(),
                    span: call.span,
                });
                ctors.push(ctor);
            }
            Fit::NeedsArguments => {
                needs.push(class.clone());
                ctors.push(None);
            }
            Fit::Refused => {
                refused = true;
                ctors.push(None);
            }
        }
    }
    if refused {
        return env.interner.mixed();
    }
    for maker in makers {
        env.exprs.record_found_maker(maker);
    }
    let attribute = match &filters.with_attribute {
        Some((_, shape)) => *shape,
        None => env.interner.null(),
    };
    let found = env.interner.generic_class(
        QName::parse(nvs_stdlib::FOUND_CLASS_NAME),
        vec![row, maker, attribute],
    );
    if !needs.is_empty() {
        env.exprs.record_create_site(CreateSite::Query {
            found,
            span: call.span,
            needs,
        });
    }
    env.exprs.record(
        call.span,
        ExprInfo::ProgramClasses {
            classes,
            maker,
            attribute: filters.with_attribute.map(|(declared, _)| declared),
            ctors,
            matches,
        },
    );
    env.interner.array(found)
}

/// What `create()` does with one listed class ([`fit_listed`]).
enum Fit {
    /// It calls this constructor, `None` for a class that declares none.
    Calls(Option<Box<ResolvedCall>>),
    /// Without a written `C`, the constructor needs arguments: each `create()`
    /// call on a row of the query is `E0744` ([`check_creates`]).
    NeedsArguments,
    /// `E0471` or `E0839` has been reported.
    Refused,
}

/// Checks one listed class's constructor against `C`'s parameters, as
/// `new class(<C's arguments>)` would be checked at the query `call`.
///
/// A constructor `call` cannot see is `E0471`, by the check a written `new`
/// runs. With a written `C`, a constructor that does not accept `C`'s
/// parameters is `E0839`, naming the class. Without one, a constructor that
/// needs arguments is left to the `create()` calls.
fn fit_listed(
    class: &QName,
    params: &[TypeId],
    maker: TypeId,
    written: bool,
    call: &Expr,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Fit {
    if let Some((owner, sig)) = resolve_method(class, "constructor", env.signatures, env.graph) {
        let before = env.diags.len();
        check_method_visibility(&owner, "constructor", &sig, call.span, ctx, env);
        if env.diags.len() > before {
            return Fit::Refused;
        }
    }
    let reason = match constructor_fitting(class, params, maker, call, ctx, env) {
        Ok(ctor) => return Fit::Calls(ctor.map(Box::new)),
        Err(_) if !written => return Fit::NeedsArguments,
        Err(reason) => reason,
    };
    let shown = env.interner.describe(maker);
    env.diags.report(
        Diagnostic::error(
            code::E_PROGRAM_CONSTRUCTOR_DOES_NOT_FIT,
            format!("`{class}`'s constructor cannot be called with `{shown}`'s parameters"),
        )
        .with_primary(call.span, format!("this query lists `{class}`"))
        .with_note(reason)
        .with_help(format!(
            "`create()` works like `new {class}(<the arguments of {shown}>)`. Change the \
             constructor of `{class}`, or the parameters of `{shown}`",
        )),
    );
    Fit::Refused
}

/// `$class->create(...)` on a `Core\Program\FoundClass<T, C, A>` row: the
/// arguments are checked against `C`'s parameters, and the call returns `T`.
/// `None` for any other call, which the ordinary method call checks.
///
/// A `C` that takes no parameter keeps the call for [`check_creates`], which
/// names each class a query lists whose constructor needs arguments.
pub(crate) fn check_create(
    expr: &Expr,
    receiver: TypeId,
    args: &CallArgs,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<TypeId> {
    let Ty::Class(qname, targs) = env.interner.get(receiver) else {
        return None;
    };
    if qname.as_str() != nvs_stdlib::FOUND_CLASS_NAME {
        return None;
    }
    let [row, maker, _] = targs[..] else {
        return None;
    };
    let Ty::CallableSig { params, .. } = env.interner.get(maker) else {
        return None;
    };
    let params = params.clone();
    let through = env.interner.callable_sig_shared(params.clone(), row);
    crate::expr::calls::check_call_through_signature(expr, through, args, live, scope, ctx, env)?;
    if matches!(
        env.exprs.lookup(expr.span),
        Some(ExprInfo::CallThroughSignature { .. })
    ) {
        env.exprs.record(
            expr.span,
            ExprInfo::FoundCreate {
                params: params.clone(),
                ret: row,
            },
        );
    }
    if params.is_empty() {
        env.exprs.record_create_site(CreateSite::Create {
            found: receiver,
            span: expr.span,
        });
    }
    Some(row)
}

/// The type of the `Core` property `name`, declared as `declared`, read off a
/// receiver of type `receiver`: the class's type arguments put in for its
/// variables, so `$class->matches` on a `FoundClass<T, C, A>` row is a list
/// of `A` payloads. Every other receiver keeps `declared`.
///
/// `matches` on a row whose `A` is `null`, a query without `withAttribute`,
/// is `E1028` at `span`, and the read is the error type.
pub(crate) fn core_property(
    receiver: TypeId,
    name: &str,
    span: Span,
    declared: TypeId,
    env: &mut Env<'_>,
) -> TypeId {
    let Ty::Class(qname, args) = env.interner.get(receiver).clone() else {
        return declared;
    };
    if args.is_empty() || !crate::core_lib::is_registered(&qname) {
        return declared;
    }
    if qname.as_str() == nvs_stdlib::FOUND_CLASS_NAME
        && name == "matches"
        && args
            .get(2)
            .is_some_and(|&attribute| matches!(env.interner.get(attribute), Ty::Null))
    {
        env.diags.report(
            Diagnostic::error(
                code::E_CLASS_QUERY_MATCHES_WITHOUT_ATTRIBUTE,
                "this row has no `matches`, because its query has no `withAttribute`",
            )
            .with_primary(span, "read here")
            .with_help(
                "add `withAttribute: X::class` to the options of `Core\\Program::classes`. To \
                 read the attributes of any class, use \
                 `Core\\Reflect\\ClassInfo::forClass($class->name)`",
            ),
        );
        return env.interner.error();
    }
    crate::generics::with_class_args(&qname, &args, declared, env.interner)
}

/// `E0744` for each `create()` call on a row of a query that lists a class
/// whose constructor needs arguments, joined over the whole program once
/// every file is checked: a row may be passed to a function in another file
/// than its query.
///
/// `Core\Program\FoundClass` is invariant and no program can make a row, so a
/// row of a given type comes from a query of that type. Each `create()` call
/// is joined with every query of its receiver's type. A program with no
/// `create()` call on a row whose `C` takes no parameter does no join.
pub(crate) fn check_creates(
    exprs: &crate::ExprTypeTable,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    let sites = exprs.create_sites();
    if !sites
        .iter()
        .any(|site| matches!(site, CreateSite::Create { .. }))
    {
        return;
    }
    for site in sites {
        let CreateSite::Create { found, span } = site else {
            continue;
        };
        for query in sites {
            let CreateSite::Query {
                found: listed,
                span: at,
                needs,
            } = query
            else {
                continue;
            };
            if listed != found {
                continue;
            }
            let names: Vec<String> = needs.iter().map(|class| format!("`{class}`")).collect();
            let names = names.join(", ");
            diags.report(
                Diagnostic::error(
                    code::E_PROGRAM_IMPLEMENTOR_NEEDS_NO_ARGUMENT_CONSTRUCTOR,
                    format!(
                        "`create()` passes no arguments, and the constructor of {names} needs \
                         arguments"
                    ),
                )
                .with_primary(*span, "this creates each class the query lists")
                .with_secondary(*at, format!("this query lists {names}"))
                .with_help(
                    "write the constructor's parameters as the second type argument of the \
                     query, such as `classes<Plugin, callable(Config): Plugin>()`, and pass \
                     them to `create()`. Or give the constructor no required parameters",
                ),
            );
        }
    }
}

/// Whether `maker` is a `callable(...)` type returning `want`, after reporting
/// `E0838` where it is not.
fn returns(maker: TypeId, want: TypeId, call: &Expr, env: &mut Env<'_>) -> bool {
    if env.interner.is_error(maker) {
        return false;
    }
    let ret = match env.interner.get(maker) {
        Ty::CallableSig { ret, .. } => Some(*ret),
        _ => None,
    };
    if ret.is_some_and(|ret| is_assignable(want, ret, env.interner, env.graph, env.signatures)) {
        return true;
    }
    let (found, wanted) = (env.interner.describe(maker), env.interner.describe(want));
    env.diags.report(
        Diagnostic::error(
            code::E_PROGRAM_CONSTRUCTORS_TYPE_ARG_NOT_A_MAKER,
            format!(
                "`Core\\Program::{CLASSES}` needs a `callable(...)` type that returns \
                 `{wanted}`, and `{found}` is not one"
            ),
        )
        .with_primary(call.span, format!("`{found}` written here"))
        .with_help(format!(
            "each row's `create()` takes the parameters of this type and returns a new \
             `{wanted}`. Write it as `callable(<the constructor's parameters>): {wanted}`"
        )),
    );
    false
}

impl Filters {
    /// Whether `class` matches every filter but `withAttribute`, which
    /// [`crate::retrieval::written_on_class`] reads.
    fn keeps(&self, class: &QName, env: &Env<'_>) -> bool {
        if let Some(name) = &self.has_method
            && resolve_method_ref(class, name, env.signatures, env.graph).is_none()
        {
            return false;
        }
        if let Some(name) = &self.declares
            && !env
                .signatures
                .get(class)
                .is_some_and(|own| own.methods.contains_key(name.as_str()))
        {
            return false;
        }
        if let Some(namespace) = &self.in_namespace {
            let full = class.as_str();
            let inside = full.len() > namespace.len()
                && full.starts_with(namespace.as_str())
                && full.as_bytes()[namespace.len()] == b'\\';
            if !inside {
                return false;
            }
        }
        self.also_is
            .iter()
            .all(|also| nvs_hir::implements_interface(class, also, env.graph))
    }
}

/// The five filters of `classes`' options bag, each read as the literal it
/// must be. Reports `E1027` for each value that is not a non-empty literal,
/// and `E0743` and `E1008` for a literal that names the wrong kind of
/// declaration. `None` once anything was reported.
///
/// The bag's own type check has run already: an argument that is not a bag
/// written in the call, and an option the bag does not have, were refused
/// there, and are skipped here.
fn read_filters(args: &CallArgs, ctx: &Ctx<'_>, env: &mut Env<'_>) -> Option<Filters> {
    let mut filters = Filters::default();
    let CallArgs::List(list) = args else {
        return Some(filters);
    };
    let Some(fields) = list.iter().find_map(|arg| match &arg.value.kind {
        ExprKind::AnonObject(fields) => Some(fields),
        _ => None,
    }) else {
        return Some(filters);
    };
    let mut ok = true;
    for field in fields {
        let option = crate::span_text(env.src, field.name).to_owned();
        let value = &field.value;
        match option.as_str() {
            "hasMethod" | "declares" | "inNamespace" => {
                let Some(text) = literal_text(&option, value, env) else {
                    ok = false;
                    continue;
                };
                match option.as_str() {
                    "hasMethod" => filters.has_method = Some(text),
                    "declares" => filters.declares = Some(text),
                    _ => {
                        filters.in_namespace = Some(text.trim_start_matches('\\').to_owned());
                    }
                }
            }
            "withAttribute" => {
                let named = match &value.kind {
                    ExprKind::ClassNameConst {
                        class: ClassTarget::Name(name),
                    } => Some((name, None)),
                    ExprKind::ClassNameConst {
                        class: ClassTarget::Expr(owner),
                    } => match &owner.kind {
                        ExprKind::ClassConstAccess {
                            class: ClassTarget::Name(name),
                            name: member,
                        } => Some((name, Some(*member))),
                        _ => None,
                    },
                    _ => None,
                };
                let Some((name, member)) = named else {
                    report_not_literal(&option, value.span, NotLiteral::Value, env);
                    ok = false;
                    continue;
                };
                let span = member.map_or(name.span, |member| name.span.to(member));
                match crate::attributes::declaration_named(name, member, span, ctx, env) {
                    Some((declared, shape, true)) if !env.interner.is_error(shape) => {
                        filters.with_attribute = Some((declared, shape));
                    }
                    Some((declared, _, false)) => {
                        report_never_read(&declared, value.span, env);
                        ok = false;
                    }
                    _ => ok = false,
                }
            }
            "alsoIs" => {
                let ExprKind::ArrayLiteral(items) = &value.kind else {
                    report_not_literal(&option, value.span, NotLiteral::Value, env);
                    ok = false;
                    continue;
                };
                if items.is_empty() {
                    report_not_literal(&option, value.span, NotLiteral::EmptyArray, env);
                    ok = false;
                    continue;
                }
                for item in items {
                    let class = match &item.value.kind {
                        ExprKind::ClassNameConst { class }
                            if item.key.is_none() && !item.spread && !item.by_ref =>
                        {
                            resolve_class(class, ctx, env)
                        }
                        _ => None,
                    };
                    let Some(class) = class else {
                        report_not_literal(&option, item.span, NotLiteral::Value, env);
                        ok = false;
                        continue;
                    };
                    let ty = env.interner.class(class);
                    match selector_of(&item.value, CLASSES, ty, env) {
                        Some(also) => filters.also_is.push(also),
                        None => ok = false,
                    }
                }
            }
            _ => {}
        }
    }
    ok.then_some(filters)
}

/// `E1029` at `span`: `withAttribute` names `declared`, which may not be
/// written on a class, a method or a property.
fn report_never_read(declared: &QName, span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_CLASS_QUERY_ATTRIBUTE_NEVER_READ,
            format!(
                "`{declared}` may not be written on a class, a method or a property, so \
                 `withAttribute` never lists a class"
            ),
        )
        .with_primary(span, "no class can match this filter")
        .with_help(format!(
            "add `class`, `method` or `property` to the `on` list of `{declared}`, or name \
             another attribute"
        )),
    );
}

/// The text of a string-literal filter, or `None` after reporting `E1027` for
/// a value that is not one or an empty one.
fn literal_text(option: &str, value: &Expr, env: &mut Env<'_>) -> Option<String> {
    let ExprKind::Str(span) = &value.kind else {
        report_not_literal(option, value.span, NotLiteral::Value, env);
        return None;
    };
    let text = crate::string_lit::cook_string_literal(env.src, *span);
    if text.is_empty() {
        report_not_literal(option, value.span, NotLiteral::EmptyString, env);
        return None;
    }
    Some(text)
}

/// Why a filter value is `E1027`.
enum NotLiteral {
    /// A variable, a call, or any other value that is not a literal.
    Value,
    /// `''`.
    EmptyString,
    /// `[]`.
    EmptyArray,
}

/// `E1027` at `span`, for the filter `option`.
fn report_not_literal(option: &str, span: Span, why: NotLiteral, env: &mut Env<'_>) {
    let (message, label) = match why {
        NotLiteral::Value => (
            format!("the filter `{option}` must be written directly in the call"),
            "the value of this is known only when the program runs",
        ),
        NotLiteral::EmptyString => (
            format!("the filter `{option}` is an empty string"),
            "an empty string is not allowed",
        ),
        NotLiteral::EmptyArray => (
            format!("the filter `{option}` is an empty array"),
            "an empty array is not allowed",
        ),
    };
    let help = if option == "alsoIs" {
        "write an array of `X::class`, such as `[Auditable::class]`. To use no filter, leave the \
         option out"
    } else if option == "withAttribute" {
        "write `X::class`, such as `Route::class`. To use no filter, leave the option out"
    } else {
        "write a string in quotes, such as `'render'`. To use no filter, leave the option out"
    };
    env.diags.report(
        Diagnostic::error(code::E_CLASS_QUERY_FILTER_NOT_LITERAL, message)
            .with_primary(span, label)
            .with_help(help),
    );
}

/// The constructor `make` calls for one listed class, already resolved as
/// `new class(<one argument per parameter of C>)` would resolve it, or the
/// reason it cannot be called that way.
///
/// `None` inside the `Ok` is a class declaring no constructor, which fits
/// exactly when `C` takes no parameters. A variadic constructor takes nothing
/// into its tail here: `C`'s parameters fill the fixed ones, so one more
/// parameter than those is refused like any other.
fn constructor_fitting(
    class: &QName,
    params: &[TypeId],
    maker: TypeId,
    call: &Expr,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Result<Option<ResolvedCall>, String> {
    let shown = env.interner.describe(maker);
    let Some((owner, sig)) = resolve_method(class, "constructor", env.signatures, env.graph) else {
        if params.is_empty() {
            return Ok(None);
        }
        return Err(format!(
            "`{class}` declares no constructor, so `new {class}()` takes no arguments, and \
             `{shown}` passes {}",
            params.len()
        ));
    };
    // The visibility `new` faces at this call, reported by the same check a
    // written `new` runs and then moved into the note: one diagnostic per
    // class, with the class named first.
    let before = env.diags.len();
    check_method_visibility(&owner, "constructor", &sig, call.span, ctx, env);
    if env.diags.len() > before {
        let reason = env
            .diags
            .iter()
            .nth(before)
            .map(|d| d.message.clone())
            .unwrap_or_default();
        env.diags.truncate(before);
        return Err(reason);
    }
    let fixed = sig.params.len() - usize::from(sig.variadic);
    if params.len() > fixed {
        return Err(format!(
            "`{owner}::constructor` takes {fixed} argument(s), and `{shown}` passes {}",
            params.len()
        ));
    }
    if sig.required() > params.len() {
        return Err(format!(
            "`{owner}::constructor` needs {} argument(s), and `{shown}` passes {}",
            sig.required(),
            params.len()
        ));
    }
    for (index, &given) in params.iter().enumerate() {
        let name = &sig.param_names[index];
        if sig.inout.get(index).copied().unwrap_or(false) {
            return Err(format!(
                "`{owner}::constructor`'s `${name}` is `inout`, and the `make` callable has no \
                 variable to pass there"
            ));
        }
        let wanted = sig.params[index];
        if !is_assignable(given, wanted, env.interner, env.graph, env.signatures) {
            let (given, wanted) = (env.interner.describe(given), env.interner.describe(wanted));
            return Err(format!(
                "parameter {} of `{shown}` is `{given}`, and `{owner}::constructor`'s `${name}` \
                 is `{wanted}`",
                index + 1
            ));
        }
    }
    let slots: std::sync::Arc<[ArgSlot]> = (0..params.len()).map(ArgSlot::Param).collect();
    Ok(Some(resolved_call(
        owner,
        "constructor",
        &sig,
        slots,
        env.signatures,
    )))
}

/// The interface or class a written type argument names, or `None` after
/// reporting `E0743` — the selector's one refusal, shared by both
/// enumerations. An error type gives `None` with no report.
///
/// A class is accepted abstract or not. What the enumeration then lists is
/// [`nvs_hir::implementors`]' answer for it: every non-abstract class that is
/// a `T`, the class itself included when it is concrete.
fn selector_of(call: &Expr, member: &str, want: TypeId, env: &mut Env<'_>) -> Option<QName> {
    let found = class_qname_of(want, env.interner).filter(|qname| {
        env.symbols
            .get(qname)
            .is_some_and(|sym| matches!(sym.kind, SymbolKind::Interface | SymbolKind::Class))
    });
    // A type argument that is the error type already reported where it is
    // written (`rule:types/one-mistake-reports-once`).
    if found.is_none() && !env.interner.is_error(want) {
        let found = env.interner.describe(want);
        env.diags.report(
            Diagnostic::error(
                code::E_PROGRAM_TYPE_ARG_NOT_A_CLASS_OR_INTERFACE,
                format!(
                    "`Core\\Program::{member}` enumerates an interface or a class, and `{found}` \
                     is neither"
                ),
            )
            .with_primary(call.span, format!("`{found}` written here"))
            .with_help(
                "the type argument is the type of each object in the result. Write an interface \
                 or a class, so that you can call its methods on each object",
            ),
        );
    }
    found
}

/// Each class's resolved `constructor` call, or `None` after reporting
/// `E0744` — `rule:programs/implementing`'s second refusal, shared by both
/// enumerations.
///
/// The entry is the one a written `new C()` records ([`ExprInfo::New`]'s
/// `ctor`): the constructor's signature plus the slots an empty argument list
/// leaves to its defaults, which `nvs-ir` materializes through its ordinary
/// argument lowering. A bare label allocated with no arguments at all, which
/// left every optional parameter unset — a `float $value = 1013.0` read `0`.
fn constructors_of(
    classes: &[QName],
    selector: &QName,
    call: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<Vec<Option<ResolvedCall>>> {
    let mut ctors = Vec::with_capacity(classes.len());
    let mut hidden = false;
    for class in classes {
        // A class declaring no `constructor` at all is the common case and the
        // one `rule:programs/implementing` is written for; `ExprInfo::New`'s own
        // `ctor` is `None` there too, and `nvs-ir` allocates without calling
        // anything.
        let Some((owner, sig)) = resolve_method(class, "constructor", env.signatures, env.graph)
        else {
            ctors.push(None);
            continue;
        };
        // The visibility a written `new` faces at this call, so a class that
        // hides its constructor is not built from outside it. Every such
        // class is reported before the enumeration is refused.
        let before = env.diags.len();
        check_method_visibility(&owner, "constructor", &sig, call.span, ctx, env);
        if env.diags.len() > before {
            hidden = true;
            continue;
        }
        if sig.required() > 0 {
            env.diags.report(
                Diagnostic::error(
                    code::E_PROGRAM_IMPLEMENTOR_NEEDS_NO_ARGUMENT_CONSTRUCTOR,
                    format!(
                        "`{class}` is a `{selector}` and its constructor takes {} \
                         required argument(s)",
                        sig.required()
                    ),
                )
                .with_primary(
                    call.span,
                    format!("this enumeration would write `new {class}()`"),
                )
                .with_help(format!(
                    "every class in the result is created with no arguments. Give `{class}` a \
                     `constructor` with no required parameters. Or use \
                     `Core\\Program::constructors<{selector}, callable(...): {selector}>()`, \
                     which passes the arguments you give it",
                )),
            );
            return None;
        }
        let (_, slots, checked) = check_args_typed(
            &CallArgs::List(Vec::new()),
            Some(sig.clone()),
            call.span,
            live,
            scope,
            ctx,
            env,
        );
        let Some(checked) = checked else {
            ctors.push(None);
            continue;
        };
        ctors.push(Some(resolved_call(
            owner,
            "constructor",
            &checked,
            slots,
            env.signatures,
        )));
    }
    (!hidden).then_some(ctors)
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_syntax::ast::StmtKind;

    use crate::expr_table::{ExprInfo, ExprTypeTable};
    use crate::ty::TypeInterner;

    /// Checks `src` and returns the table plus the span of its **first
    /// expression statement**, which every fixture that reads the table
    /// writes as the enumeration and nothing else. A fixture that only reads
    /// the diagnostics may write none, and gets its last statement's span.
    fn check(src: &str) -> (ExprTypeTable, nvs_diagnostics::Span, Diagnostics) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = nvs_syntax::parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = nvs_hir::resolve_file(&stmts, map.file(file), &mut diags);
        let mut interner = TypeInterner::new();
        let mut exprs = ExprTypeTable::new();
        crate::check_program(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module,
            &mut interner,
            &mut exprs,
            &mut diags,
        );
        let span = stmts
            .iter()
            .find_map(|stmt| match &stmt.kind {
                StmtKind::Expr(expr) => Some(expr.span),
                _ => None,
            })
            .or_else(|| stmts.last().map(|stmt| stmt.span))
            .expect("fixture must write a statement");
        (exprs, span, diags)
    }

    /// `rule:programs/implementing`, all four clauses of it at once: the call records the
    /// expansion rather than a call, the entries are the **non-abstract**
    /// classes reaching the interface, they are **sorted by fully-qualified
    /// name**, and each carries the constructor `nvs-ir` is to name — the
    /// declaring one, or `None` where the class declares none.
    // covers: Core\Program::implementing
    #[test]
    fn program_implementing_expands_to_new_expressions() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Module { public function tag(): string; }\n\
             class Zulu implements Module { public function tag(): string { return \"z\"; } }\n\
             class Alpha implements Module {\n\
                 public function constructor() {}\n\
                 public function tag(): string { return \"a\"; }\n\
             }\n\
             abstract class Base implements Module { public function tag(): string { return \"b\"; } }\n\
             Core\\Program::implementing<Module>();\n",
        );
        assert!(!diags.has_errors(), "fixture failed to check: {diags:?}");
        let Some(ExprInfo::ProgramInstances { classes, ctors }) = exprs.lookup(span) else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        let names: Vec<String> = classes.iter().map(ToString::to_string).collect();
        // Source order is `Zulu`, `Alpha`; the answer is not.
        assert_eq!(names, ["Alpha", "Zulu"]);
        let labels: Vec<Option<String>> = ctors
            .iter()
            .map(|ctor| ctor.as_ref().map(|call| call.label().to_string()))
            .collect();
        assert_eq!(labels, [Some("Alpha::constructor".to_owned()), None]);
    }

    /// `rule:programs/implementing`'s class selector over an abstract base: it
    /// lists its concrete descendants, a concrete class in the middle is
    /// listed, and a class two levels down under an abstract one is reached.
    /// The answer is asserted whole, so a walk that listed the abstract
    /// classes or stopped at the first level fails here.
    #[test]
    fn program_implementing_takes_an_abstract_class_and_lists_its_concrete_subclasses() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             abstract class Exporter {}\n\
             class Csv extends Exporter {}\n\
             class Tsv extends Csv {}\n\
             abstract class Partial extends Csv {}\n\
             class Wide extends Partial {}\n\
             class Loose {}\n\
             Core\\Program::implementing<Exporter>();\n",
        );
        assert!(!diags.has_errors(), "fixture failed to check: {diags:?}");
        let Some(ExprInfo::ProgramInstances { classes, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        let names: Vec<String> = classes.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["Csv", "Tsv", "Wide"]);
    }

    /// `rule:programs/implementing`: a concrete `T` is in its own list, ahead
    /// of its subclasses only because its name sorts first.
    #[test]
    fn program_implementing_takes_a_concrete_class_and_lists_it_with_its_subclasses() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             class Csv {}\n\
             class Tsv extends Csv {}\n\
             Core\\Program::implementing<Csv>();\n",
        );
        assert!(!diags.has_errors(), "fixture failed to check: {diags:?}");
        let Some(ExprInfo::ProgramInstances { classes, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        let names: Vec<String> = classes.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["Csv", "Tsv"], "a concrete `T` is in its own list");
    }

    /// The selector's one refusal, reported where the type argument is
    /// written, for each kind of type that is neither an interface nor a
    /// class: an enum is the named type a check for "any named type" would
    /// let through, a shape is a type with fields, and `int` names no
    /// declaration at all.
    #[test]
    fn program_implementing_refuses_an_enum_a_shape_and_a_scalar() {
        for selector in ["Suit", "{name: string}", "int"] {
            let (exprs, span, diags) = check(&format!(
                "<?nvs\n\
                 enum Suit {{ Hearts = 1 }}\n\
                 Core\\Program::implementing<{selector}>();\n",
            ));
            assert!(
                diags.iter().any(|d| d.code
                    == Some(nvs_diagnostics::code::E_PROGRAM_TYPE_ARG_NOT_A_CLASS_OR_INTERFACE)),
                "expected E0743 for `{selector}`, got: {diags:?}"
            );
            assert!(
                !matches!(exprs.lookup(span), Some(ExprInfo::ProgramInstances { .. })),
                "a refused enumeration of `{selector}` must record nothing for `nvs-ir` to lower"
            );
        }
    }

    /// `rule:programs/implementing`'s second refusal, and the bound it rests on asserted from both
    /// sides: what the expansion cannot write is `new Needy(8080)`, so the
    /// test is `required() > 0` rather than "declares a constructor" — the
    /// same class with the same parameter *defaulted* is enumerated and
    /// carries its constructor. A member that read the parameter count
    /// instead would refuse both and still look right on the first half
    /// alone. The class is named in the message because the fix is in that
    /// class rather than at the call the diagnostic points at.
    #[test]
    fn an_implementor_without_a_no_argument_constructor_is_named() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Module { public function tag(): string; }\n\
             class Needy implements Module {\n\
                 public function constructor(int $port) {}\n\
                 public function tag(): string { return \"n\"; }\n\
             }\n\
             Core\\Program::implementing<Module>();\n",
        );
        let named = diags.iter().find(|d| {
            d.code
                == Some(nvs_diagnostics::code::E_PROGRAM_IMPLEMENTOR_NEEDS_NO_ARGUMENT_CONSTRUCTOR)
        });
        let named = named.unwrap_or_else(|| panic!("expected E0744, got: {diags:?}"));
        assert!(
            named.message.contains("Needy"),
            "the diagnostic must name the class to fix: {}",
            named.message
        );
        assert!(
            !matches!(exprs.lookup(span), Some(ExprInfo::ProgramInstances { .. })),
            "a refused enumeration must record nothing for `nvs-ir` to lower"
        );

        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Module { public function tag(): string; }\n\
             class Needy implements Module {\n\
                 public function constructor(int $port = 8080) {}\n\
                 public function tag(): string { return \"n\"; }\n\
             }\n\
             Core\\Program::implementing<Module>();\n",
        );
        assert!(
            !diags.has_errors(),
            "an optional argument is not one: {diags:?}"
        );
        let Some(ExprInfo::ProgramInstances { classes, ctors }) = exprs.lookup(span) else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        assert_eq!(
            classes.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["Needy"]
        );
        let [Some(ctor)] = ctors.as_slice() else {
            panic!("one resolved constructor: {ctors:?}");
        };
        assert_eq!(
            (ctor.class.to_string().as_str(), &*ctor.method),
            ("Needy", "constructor")
        );
        // The optional parameter is one the constructor's own default fills:
        // the call carries the signature `new Needy()` would carry, and no
        // written slot, which is what makes the instance carry `1` rather
        // than an unset slot.
        assert!(
            ctor.arg_slots.is_empty(),
            "nothing was written: {:?}",
            ctor.arg_slots
        );
        assert_eq!(
            ctor.param_tys.len(),
            1,
            "one parameter for the default to fill: {:?}",
            ctor.param_names
        );
    }

    /// `rule:programs/implementing-with`: the joined form records the
    /// enumeration's list beside one folded payload per class — the matching
    /// literal as a shape constant, `null` where the class's member carries
    /// none — in the enumeration's order.
    // covers: Core\Program::implementingWith
    #[test]
    fn program_implementing_with_records_one_payload_per_class() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             attribute Order on class, method { order: int }\n\
             interface Module { public function tag(): string; }\n\
             class Beta implements Module {\n\
                 #[Order(order: 2)]\n\
                 public function tag(): string { return \"b\"; }\n\
             }\n\
             class Alpha implements Module {\n\
                 public function tag(): string { return \"a\"; }\n\
             }\n\
             Core\\Program::implementingWith<Module, Order>(\"tag\");\n",
        );
        assert!(!diags.has_errors(), "the join was refused: {diags:?}");
        let Some(ExprInfo::ProgramInstancesWith {
            classes,
            ctors,
            payloads,
        }) = exprs.lookup(span)
        else {
            panic!("the call recorded no join: {:?}", exprs.lookup(span));
        };
        assert_eq!(
            classes.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["Alpha", "Beta"]
        );
        assert!(
            ctors.iter().all(Option::is_none),
            "no class declares a constructor: {ctors:?}"
        );
        let [alpha, beta] = payloads.as_slice() else {
            panic!("one payload per class: {payloads:?}");
        };
        assert!(
            matches!(alpha, crate::defaults::ConstArg::Null),
            "a class whose member carries no match folds to `null`: {alpha:?}"
        );
        let crate::defaults::ConstArg::Shape(fields) = beta else {
            panic!("the matched literal folds to a shape: {beta:?}");
        };
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].0, "order");
        assert!(matches!(fields[0].1, crate::defaults::ConstArg::Int(2)));
    }

    /// `rule:programs/implementing-with`: `I` selects exactly as
    /// `implementing<I>` does, so a class selects its concrete classes, itself
    /// included, and the abstract one in between is not a row.
    #[test]
    fn program_implementing_with_takes_a_class() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             attribute Order on class, method { order: int }\n\
             class Page {}\n\
             abstract class Section extends Page {}\n\
             #[Order(order: 1)]\n\
             class About extends Section {}\n\
             Core\\Program::implementingWith<Page, Order>();\n",
        );
        assert!(!diags.has_errors(), "the join was refused: {diags:?}");
        let Some(ExprInfo::ProgramInstancesWith {
            classes, payloads, ..
        }) = exprs.lookup(span)
        else {
            panic!("the call recorded no join: {:?}", exprs.lookup(span));
        };
        assert_eq!(
            classes.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["About", "Page"]
        );
        let [about, page] = payloads.as_slice() else {
            panic!("one payload per class: {payloads:?}");
        };
        assert!(
            matches!(about, crate::defaults::ConstArg::Shape(_)),
            "`About`'s own attribute is its row's: {about:?}"
        );
        assert!(
            matches!(page, crate::defaults::ConstArg::Null),
            "`Page` carries no attribute: {page:?}"
        );
    }

    /// The codes of every error `diags` holds, in report order.
    fn codes(diags: &Diagnostics) -> Vec<&'static str> {
        diags
            .iter()
            .filter_map(|d| d.code.map(|code| code.as_str()))
            .collect()
    }

    /// `rule:programs/constructors`: the call records the list rather than a
    /// call, one resolved constructor per class, and `C`'s parameter list —
    /// which is every callable's own, so `nvs-ir` builds one callable per class
    /// from it.
    // covers: Core\Program::constructors
    #[test]
    fn program_constructors_expands_to_one_typed_callable_per_class() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Module { public function tag(): string; }\n\
             class Beta implements Module {\n\
                 public function constructor(public int $port) {}\n\
                 public function tag(): string { return \"b\"; }\n\
             }\n\
             class Alpha implements Module {\n\
                 public function constructor(public int $port) {}\n\
                 public function tag(): string { return \"a\"; }\n\
             }\n\
             Core\\Program::constructors<Module, callable(int): Module>();\n",
        );
        assert!(!diags.has_errors(), "the call was refused: {diags:?}");
        let Some(ExprInfo::ProgramConstructors {
            classes,
            ctors,
            params,
        }) = exprs.lookup(span)
        else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        assert_eq!(params.len(), 1, "one parameter, `C`'s `int`");
        assert_eq!(
            classes.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["Alpha", "Beta"]
        );
        let labels: Vec<String> = ctors
            .iter()
            .map(|ctor| {
                let ctor = ctor.as_ref().expect("both classes declare a constructor");
                format!("{}::{}", ctor.class, ctor.method)
            })
            .collect();
        assert_eq!(labels, ["Alpha::constructor", "Beta::constructor"]);
    }

    /// `rule:programs/constructors`: "one row per class `implementing<T>()`
    /// would list, in the same order". The two lists are asked of one program
    /// and compared whole, so a member that sorted or filtered on its own
    /// fails here while still looking right alone.
    #[test]
    fn program_constructors_lists_the_classes_implementing_lists_in_its_order() {
        let declarations = "interface Module { public function tag(): string; }\n\
             class Zulu implements Module { public function tag(): string { return \"z\"; } }\n\
             class Mike implements Module { public function tag(): string { return \"m\"; } }\n\
             abstract class Base implements Module {}\n\
             class Alpha extends Base { public function tag(): string { return \"a\"; } }\n";
        let (exprs, span, diags) = check(&format!(
            "<?nvs\n{declarations}Core\\Program::implementing<Module>();\n"
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        let Some(ExprInfo::ProgramInstances { classes, .. }) = exprs.lookup(span) else {
            panic!(
                "`implementing` recorded no expansion: {:?}",
                exprs.lookup(span)
            );
        };
        let listed: Vec<String> = classes.iter().map(ToString::to_string).collect();

        let (exprs, span, diags) = check(&format!(
            "<?nvs\n{declarations}Core\\Program::constructors<Module, callable(): Module>();\n"
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        let Some(ExprInfo::ProgramConstructors { classes, .. }) = exprs.lookup(span) else {
            panic!(
                "`constructors` recorded no expansion: {:?}",
                exprs.lookup(span)
            );
        };
        let made: Vec<String> = classes.iter().map(ToString::to_string).collect();
        assert_eq!(listed, ["Alpha", "Mike", "Zulu"]);
        assert_eq!(made, listed, "the two lists can be zipped");
    }

    /// The limit `implementing` has and this member lifts: a constructor with
    /// a required parameter is enumerated, and its resolved call fills one
    /// slot per parameter of `C`, leaving the defaulted one after it to the
    /// constructor's own default.
    #[test]
    fn program_constructors_accepts_a_constructor_that_takes_arguments() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Module { public function tag(): string; }\n\
             class Needy implements Module {\n\
                 public function constructor(public int $port, public string $host = \"local\") {}\n\
                 public function tag(): string { return \"n\"; }\n\
             }\n\
             Core\\Program::constructors<Module, callable(int): Module>();\n",
        );
        assert!(
            !diags.has_errors(),
            "a required argument `C` passes is accepted: {diags:?}"
        );
        let Some(ExprInfo::ProgramConstructors { ctors, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no expansion: {:?}", exprs.lookup(span));
        };
        let [Some(ctor)] = ctors.as_slice() else {
            panic!("one resolved constructor: {ctors:?}");
        };
        assert_eq!(
            *ctor.arg_slots,
            [crate::expr_table::ArgSlot::Param(0)],
            "one slot per parameter of `C`"
        );
        assert_eq!(ctor.param_tys.len(), 2, "the default fills the second");
    }

    /// `C`'s refusal, `E0838`, for each way it can be wrong: bare `callable`
    /// names no parameters, a return type a `T` is not assignable to, and a
    /// type that is not callable at all. Nothing is recorded for `nvs-ir`.
    #[test]
    fn program_constructors_needs_a_callable_returning_t() {
        for maker in ["callable", "callable(int): string", "int"] {
            let (exprs, span, diags) = check(&format!(
                "<?nvs\n\
                 interface Module {{ public function tag(): string; }}\n\
                 Core\\Program::constructors<Module, {maker}>();\n",
            ));
            assert_eq!(codes(&diags), ["E0838"], "for `{maker}`: {diags:?}");
            assert!(
                !matches!(
                    exprs.lookup(span),
                    Some(ExprInfo::ProgramConstructors { .. })
                ),
                "a refused call of `{maker}` must record nothing for `nvs-ir` to lower"
            );
        }
    }

    /// `E0839`, one per class that does not fit, each naming its class: one
    /// argument too few, one too many and one of the wrong type. The class
    /// that fits between them is not named, so a check that refused the whole
    /// list for one class fails here.
    #[test]
    fn program_constructors_names_the_class_whose_constructor_does_not_fit() {
        let (exprs, span, diags) = check(
            "<?nvs\n\
             interface Job { public function run(): void; }\n\
             class Mailer implements Job {\n\
                 public function constructor(public string $host, public int $port) {}\n\
                 public function run(): void {}\n\
             }\n\
             class Sweeper implements Job { public function run(): void {} }\n\
             class Timer implements Job {\n\
                 public function constructor(public int $seconds) {}\n\
                 public function run(): void {}\n\
             }\n\
             class Fits implements Job {\n\
                 public function constructor(public string $name) {}\n\
                 public function run(): void {}\n\
             }\n\
             Core\\Program::constructors<Job, callable(string): Job>();\n",
        );
        assert_eq!(codes(&diags), ["E0839", "E0839", "E0839"], "{diags:?}");
        let named: Vec<&str> = diags
            .iter()
            .map(|d| {
                ["Mailer", "Sweeper", "Timer", "Fits"]
                    .into_iter()
                    .find(|class| d.message.starts_with(&format!("`{class}`")))
                    .unwrap_or("")
            })
            .collect();
        assert_eq!(named, ["Mailer", "Sweeper", "Timer"]);
        assert!(
            diags
                .iter()
                .all(|d| d.notes.iter().any(|note| !note.starts_with("help:"))),
            "each carries its reason as a note: {diags:?}"
        );
        assert!(
            !matches!(
                exprs.lookup(span),
                Some(ExprInfo::ProgramConstructors { .. })
            ),
            "a refused call must record nothing for `nvs-ir` to lower"
        );
    }

    /// "the visibility `new` faces there": a private constructor is refused
    /// from outside the class, with the ordinary visibility error as the
    /// note, and accepted from the class's own body, where `new` reaches it.
    #[test]
    fn program_constructors_respects_a_private_constructor() {
        let vault = "interface Job { public function run(): void; }\n\
             class Vault implements Job {\n\
                 private function constructor(public string $key) {}\n\
                 public function run(): void {}\n\
                 public static function makers(): array<{class: string, make: callable(string): Job}> {\n\
                     return Core\\Program::constructors<Job, callable(string): Job>();\n\
                 }\n\
             }\n";
        let (_, _, diags) = check(&format!(
            "<?nvs\n{vault}Core\\Program::constructors<Job, callable(string): Job>();\n"
        ));
        assert_eq!(
            codes(&diags),
            ["E0839"],
            "refused outside `Vault`: {diags:?}"
        );
        let refused = diags.iter().next().expect("one diagnostic");
        assert!(refused.message.contains("Vault"), "{}", refused.message);
        assert!(
            refused.notes.iter().any(|note| note.contains("private")),
            "the note is the visibility error: {:?}",
            refused.notes
        );

        let (_, _, diags) = check(&format!("<?nvs\n{vault}Vault::makers();\n"));
        assert!(!diags.has_errors(), "accepted inside `Vault`: {diags:?}");
    }

    /// The classes `rule:programs/classes`' query at `span` recorded, by full
    /// name, after asserting `src` checked clean.
    fn listed(src: &str) -> Vec<String> {
        let (exprs, span, diags) = check(src);
        assert!(!diags.has_errors(), "the query was refused: {diags:?}");
        let Some(ExprInfo::ProgramClasses { classes, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no query: {:?}", exprs.lookup(span));
        };
        classes.iter().map(ToString::to_string).collect()
    }

    /// `rule:programs/classes`: without `T` the query lists every class the
    /// program declares. An interface, an abstract class and an enum are not
    /// listed. The `#[TestOnly]` filter is `listed_implementors`', shared, and
    /// `nvs-cli`'s `test_only_run` runs it on a whole program.
    // covers: Core\Program::classes
    #[test]
    fn program_classes_without_a_type_lists_every_discoverable_class() {
        let classes = listed(
            "<?nvs\n\
             interface Plugin { public function render(): void; }\n\
             abstract class Base {}\n\
             enum Mode { On, Off }\n\
             class Shop extends Base {}\n\
             class Blog implements Plugin { public function render(): void {} }\n\
             Core\\Program::classes();\n",
        );
        assert_eq!(classes, ["Blog", "Shop"]);
    }

    /// `rule:programs/classes`: membership is `is`, the order is the full
    /// class name, and an abstract class in between is not listed.
    #[test]
    fn program_classes_lists_by_full_class_name_and_never_an_abstract_class() {
        let classes = listed(
            "<?nvs\n\
             interface Plugin { public function render(): void; }\n\
             abstract class Base implements Plugin { public function render(): void {} }\n\
             class Zed extends Base {}\n\
             class Ant implements Plugin { public function render(): void {} }\n\
             class Other {}\n\
             Core\\Program::classes<Plugin>();\n",
        );
        assert_eq!(classes, ["Ant", "Zed"]);
    }

    /// `rule:programs/classes`: every filter is joined with AND.
    #[test]
    fn program_classes_ands_every_filter() {
        let classes = listed(
            "<?nvs\n\
             attribute Order on class, method { order: int }\n\
             interface Plugin {}\n\
             class Both implements Plugin {\n\
                 #[Order(order: 1)]\n\
                 public function render(): void {}\n\
             }\n\
             class MethodOnly implements Plugin { public function render(): void {} }\n\
             #[Order(order: 2)]\n\
             class AttributeOnly implements Plugin {}\n\
             Core\\Program::classes<Plugin>({ hasMethod: 'render', withAttribute: Order::class });\n",
        );
        assert_eq!(classes, ["Both"]);
    }

    /// `rule:programs/classes`: `hasMethod` counts an inherited method, and
    /// `declares` counts only a method the class itself declares.
    #[test]
    fn program_classes_has_method_counts_an_inherited_method_and_declares_does_not() {
        let fixture = |filter: &str| {
            format!(
                "<?nvs\n\
                 interface Plugin {{}}\n\
                 class Base implements Plugin {{ public function render(): void {{}} }}\n\
                 class Child extends Base {{}}\n\
                 class Other implements Plugin {{ public static function render(): void {{}} }}\n\
                 class Silent implements Plugin {{}}\n\
                 Core\\Program::classes<Plugin>({{ {filter}: 'render' }});\n"
            )
        };
        assert_eq!(listed(&fixture("hasMethod")), ["Base", "Child", "Other"]);
        assert_eq!(listed(&fixture("declares")), ["Base", "Other"]);
    }

    /// `rule:programs/classes`: `inNamespace` matches whole namespace
    /// segments, and a leading `\` is ignored.
    #[test]
    fn program_classes_in_namespace_matches_whole_namespace_segments() {
        let files = [
            ("admin.nvs", "<?nvs\nnamespace App\\Admin;\nclass Page {}\n"),
            (
                "tools.nvs",
                "<?nvs\nnamespace App\\AdminTools;\nclass Page {}\n",
            ),
            ("app.nvs", "<?nvs\nnamespace App;\nclass Admin {}\n"),
        ];
        let query = |namespace: &str| {
            format!("Core\\Program::classes({{ inNamespace: '{namespace}' }});\n")
        };
        let scratch = "program-classes-namespace";
        assert_eq!(
            listed_from_files(scratch, &query("App\\\\Admin"), &files),
            ["App\\Admin\\Page"]
        );
        assert_eq!(
            listed_from_files(scratch, &query("\\\\App\\\\Admin"), &files),
            ["App\\Admin\\Page"]
        );
        assert_eq!(
            listed_from_files(scratch, &query("App"), &files),
            ["App\\Admin", "App\\Admin\\Page", "App\\AdminTools\\Page"]
        );
    }

    /// The classes the query in `entry` lists, with each of `files` written
    /// beside it in a scratch folder and `require`d by it: a file has one
    /// namespace, so a fixture with several needs several files.
    fn listed_from_files(name: &str, entry: &str, files: &[(&str, &str)]) -> Vec<String> {
        let dir = nvs_repo::scratch(name);
        let mut requires = String::new();
        for (path, text) in files {
            std::fs::write(dir.join(path), text).expect("write a file");
            requires.push_str(&format!("require './{path}';\n"));
        }
        let entry_path = dir.join("main.nvs");
        std::fs::write(&entry_path, format!("<?nvs\n{requires}{entry}")).expect("write the entry");
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        let entry_id = map.load(&entry_path).expect("load the entry");
        let stmts = nvs_syntax::parse_file(map.file(entry_id), &mut diags);
        assert!(!diags.has_errors(), "the entry failed to parse: {diags:?}");
        // A `require` is an expression statement too, so the query is the last.
        let span = stmts
            .iter()
            .rev()
            .find_map(|stmt| match &stmt.kind {
                StmtKind::Expr(expr) => Some(expr.span),
                _ => None,
            })
            .expect("the entry writes the query as an expression statement");
        let (module, loaded, _) = nvs_hir::resolve_program(
            entry_id,
            stmts,
            &mut map,
            nvs_hir::CoreRoster::Trusted,
            &mut diags,
        );
        let program: Vec<_> = loaded
            .iter()
            .map(|file| crate::ProgramFile {
                src: map.file(file.id),
                stmts: &file.stmts,
            })
            .collect();
        let mut interner = TypeInterner::new();
        let mut exprs = ExprTypeTable::new();
        crate::check_program(&program, &module, &mut interner, &mut exprs, &mut diags);
        assert!(!diags.has_errors(), "the query was refused: {diags:?}");
        let Some(ExprInfo::ProgramClasses { classes, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no query: {:?}", exprs.lookup(span));
        };
        classes.iter().map(ToString::to_string).collect()
    }

    /// `rule:programs/classes`: `alsoIs` keeps only the classes that are
    /// also each type it lists, and the row type stays `T`.
    #[test]
    fn program_classes_also_is_keeps_the_row_type() {
        let decls = "interface Plugin {}\n\
             interface Auditable {}\n\
             class Audited implements Plugin, Auditable {}\n\
             class Plain implements Plugin {}\n\
             class Sink {\n\
                 public static function plugins(array<Core\\Program\\FoundClass<Plugin>> $rows): void {}\n\
                 public static function audited(array<Core\\Program\\FoundClass<Auditable>> $rows): void {}\n\
             }\n";
        let query = "Core\\Program::classes<Plugin>({ alsoIs: [Auditable::class] })";
        assert_eq!(listed(&format!("<?nvs\n{decls}{query};\n")), ["Audited"]);
        let (_, _, diags) = check(&format!("<?nvs\n{decls}Sink::plugins({query});\n"));
        assert!(
            !diags.has_errors(),
            "the row is a FoundClass<Plugin>: {diags:?}"
        );
        let (_, _, diags) = check(&format!("<?nvs\n{decls}Sink::audited({query});\n"));
        assert!(diags.has_errors(), "the row is not a FoundClass<Auditable>");
    }

    /// `rule:programs/classes`: a filter value that is not a literal, an
    /// empty string and an empty array are `E1027`, each reported.
    #[test]
    fn program_classes_needs_a_non_empty_literal_for_every_filter() {
        let (_, _, diags) = check(
            "<?nvs\n\
             interface Plugin {}\n\
             class Blog implements Plugin {}\n\
             string $name = 'render';\n\
             Core\\Program::classes<Plugin>({\n\
                 hasMethod: $name,\n\
                 declares: '',\n\
                 withAttribute: $name,\n\
                 inNamespace: 'App',\n\
                 alsoIs: [],\n\
             });\n",
        );
        assert_eq!(
            codes(&diags),
            ["E1027", "E1027", "E1027", "E1027"],
            "{diags:?}"
        );
    }

    use crate::defaults::ConstArg;

    /// Two plugins, one of whose constructors needs an argument.
    const NEEDS_AN_ARGUMENT: &str = "interface Plugin {}\n\
         class Blog implements Plugin { public function constructor(public int $id) {} }\n\
         class Shop implements Plugin {}\n";

    /// `rule:programs/classes`: without `C`, a listed class whose constructor
    /// needs an argument is `E0744` at each `create()` call, naming the class.
    /// A query that never calls `create()` lists it freely, and a row passed to
    /// a function still reaches its query.
    // covers: Core\Program\FoundClass::create
    #[test]
    fn program_classes_create_needs_a_no_argument_constructor_only_where_it_is_called() {
        let (_, _, diags) = check(&format!(
            "<?nvs\n{NEEDS_AN_ARGUMENT}Core\\Program::classes<Plugin>();\n"
        ));
        assert!(!diags.has_errors(), "no create() is called: {diags:?}");

        let (_, _, diags) = check(&format!(
            "<?nvs\n{NEEDS_AN_ARGUMENT}\
             foreach (Core\\Program::classes<Plugin>() as var $class) {{ $class->create(); }}\n"
        ));
        assert_eq!(codes(&diags), ["E0744"], "{diags:?}");
        let message = &diags.iter().next().expect("one error").message;
        assert!(message.contains("`Blog`"), "{message}");
        assert!(!message.contains("`Shop`"), "{message}");

        let (_, _, diags) = check(&format!(
            "<?nvs\n{NEEDS_AN_ARGUMENT}\
             class Maker {{\n\
                 public static function make(Core\\Program\\FoundClass<Plugin> $row): Plugin {{\n\
                     return $row->create();\n\
                 }}\n\
             }}\n\
             var $rows = Core\\Program::classes<Plugin>();\n"
        ));
        assert_eq!(codes(&diags), ["E0744"], "a row passed on: {diags:?}");
    }

    /// `rule:programs/classes`: with `C`, `create()` takes `C`'s arguments,
    /// each checked against its parameter, and returns `T`. The query records
    /// the constructor each class's `create()` calls.
    #[test]
    fn program_classes_create_takes_the_arguments_c_names() {
        let decls = "interface Plugin {}\n\
             class Blog implements Plugin { public function constructor(public int $id) {} }\n\
             class Shop implements Plugin { public function constructor(int $id, string $name = 'shop') {} }\n";
        let query = "Core\\Program::classes<Plugin, callable(int): Plugin>()";
        let (exprs, span, diags) = check(&format!("<?nvs\n{decls}{query};\n"));
        assert!(!diags.has_errors(), "{diags:?}");
        let Some(ExprInfo::ProgramClasses { classes, ctors, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no query: {:?}", exprs.lookup(span));
        };
        assert_eq!(classes.len(), 2);
        assert!(ctors.iter().all(Option::is_some), "{ctors:?}");

        let (_, _, diags) = check(&format!(
            "<?nvs\n{decls}\
             foreach ({query} as var $class) {{ Plugin $made = $class->create(7); }}\n"
        ));
        assert!(!diags.has_errors(), "create(7) returns a Plugin: {diags:?}");

        let (_, _, diags) = check(&format!(
            "<?nvs\n{decls}\
             foreach ({query} as var $class) {{ $class->create('seven'); }}\n"
        ));
        assert!(diags.has_errors(), "a string is not an int");
        let (_, _, diags) = check(&format!(
            "<?nvs\n{decls}\
             foreach ({query} as var $class) {{ $class->create(); }}\n"
        ));
        assert!(diags.has_errors(), "create() needs the int C names");
    }

    /// `rule:programs/classes`: with `C`, a listed class whose constructor
    /// cannot be called with `C`'s arguments is `E0839` at the query, naming
    /// the class, whether or not `create()` is called.
    #[test]
    fn program_classes_create_names_the_class_whose_constructor_does_not_fit() {
        let (_, _, diags) = check(
            "<?nvs\n\
             interface Plugin {}\n\
             class Blog implements Plugin { public function constructor(public int $id) {} }\n\
             class Shop implements Plugin { public function constructor(public string $name) {} }\n\
             Core\\Program::classes<Plugin, callable(int): Plugin>();\n",
        );
        assert_eq!(codes(&diags), ["E0839"], "{diags:?}");
        let message = &diags.iter().next().expect("one error").message;
        assert!(message.contains("`Shop`"), "{message}");
    }

    /// `rule:programs/classes`: a constructor the query cannot see is `E0471`,
    /// as it is for a written `new`, and the same query inside the class is
    /// allowed.
    #[test]
    fn program_classes_create_faces_constructor_visibility() {
        let vault = "class Vault {\n\
                 private function constructor() {}\n\
                 public static function rows(): void { Core\\Program::classes<Vault>(); }\n\
             }\n";
        let (_, _, diags) = check(&format!("<?nvs\n{vault}Core\\Program::classes<Vault>();\n"));
        assert_eq!(codes(&diags), ["E0471"], "{diags:?}");
        let (_, _, diags) = check(&format!("<?nvs\n{vault}Vault::rows();\n"));
        assert!(!diags.has_errors(), "allowed inside `Vault`: {diags:?}");
    }

    /// `rule:programs/classes`: `matches` lists each place the attribute is
    /// written, the class first, then the class's own members in the order
    /// written, then inherited members from the nearest parent outward. A
    /// repeatable attribute written twice is two entries.
    #[test]
    fn program_classes_matches_lists_every_place_the_attribute_is_written() {
        let src = "<?nvs\n\
             repeatable attribute Tag on class, method, property { label: string }\n\
             class Base {\n\
                 #[Tag(label: 'base')]\n\
                 public function inherited(): void {}\n\
             }\n\
             #[Tag(label: 'class')]\n\
             class Page extends Base {\n\
                 #[Tag(label: 'second')]\n\
                 public function second(): void {}\n\
                 #[Tag(label: 'first')]\n\
                 #[Tag(label: 'again')]\n\
                 public string $first = '';\n\
             }\n\
             Core\\Program::classes<Page>({ withAttribute: Tag::class });\n";
        let (exprs, span, diags) = check(src);
        assert!(!diags.has_errors(), "{diags:?}");
        let Some(ExprInfo::ProgramClasses { matches, .. }) = exprs.lookup(span) else {
            panic!("the call recorded no query: {:?}", exprs.lookup(span));
        };
        let [page] = matches.as_slice() else {
            panic!("one class: {matches:?}");
        };
        let seen: Vec<(String, &str, String)> = page
            .iter()
            .map(|found| {
                let ConstArg::Shape(fields) = &found.payload else {
                    panic!("a payload is a shape: {found:?}");
                };
                let label = format!("{:?}", fields[0].1);
                (found.member.clone(), found.target.as_str(), label)
            })
            .collect();
        let want = [
            ("", "class", "class"),
            ("second", "method", "second"),
            ("first", "property", "first"),
            ("first", "property", "again"),
            ("inherited", "method", "base"),
        ];
        assert_eq!(seen.len(), want.len(), "{seen:?}");
        for ((member, target, label), (want_member, want_target, want_label)) in
            seen.iter().zip(want)
        {
            assert_eq!(
                (member.as_str(), *target),
                (want_member, want_target),
                "{seen:?}"
            );
            assert!(label.contains(want_label), "{seen:?}");
        }

        let (_, _, diags) = check(&format!(
            "{}foreach (Core\\Program::classes<Page>({{ withAttribute: Tag::class }}) as var $c) {{\n\
                 foreach ($c->matches as var $m) {{ string $label = $m->attribute->label; }}\n\
             }}\n",
            src.trim_end_matches("Core\\Program::classes<Page>({ withAttribute: Tag::class });\n")
        ));
        assert!(
            !diags.has_errors(),
            "matches is typed by the attribute: {diags:?}"
        );
    }

    /// `rule:programs/classes`: reading `matches` on a row of a query without
    /// `withAttribute` is `E1028`.
    #[test]
    fn program_classes_matches_without_with_attribute_does_not_compile() {
        let (_, _, diags) = check(
            "<?nvs\n\
             interface Plugin {}\n\
             class Blog implements Plugin {}\n\
             foreach (Core\\Program::classes<Plugin>() as var $class) { var $m = $class->matches; }\n",
        );
        assert_eq!(codes(&diags), ["E1028"], "{diags:?}");
        let (_, _, diags) = check(
            "<?nvs\n\
             interface Plugin {}\n\
             class Blog implements Plugin {}\n\
             foreach (Core\\Program::classes<Plugin>() as var $class) { string $n = $class->name; }\n",
        );
        assert!(!diags.has_errors(), "`name` is on every row: {diags:?}");
    }

    /// `rule:programs/classes`: `withAttribute` naming an attribute that may
    /// be written on none of a class, a method and a property is `E1029`.
    #[test]
    fn program_classes_with_attribute_needs_a_site_the_query_reads() {
        let (_, _, diags) = check(
            "<?nvs\n\
             attribute Note on parameter { text: string }\n\
             class Blog {}\n\
             Core\\Program::classes({ withAttribute: Note::class });\n",
        );
        assert_eq!(codes(&diags), ["E1029"], "{diags:?}");
    }
}
