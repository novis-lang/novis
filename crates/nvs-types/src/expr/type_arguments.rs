//! `is` and `as` with a generic class, such as `Iterator<int>` or
//! `Core\ObjectMap<string, int>` (`rule:types/type-test`).
//!
//! An object carries its class at run time and no type arguments. The test of
//! a generic class is therefore the test of the class alone, and every
//! argument it is written with has to follow from the type the checker already
//! knows. Where it does not, the value would be read at a wrong type: a
//! pointer as a number, or a `tainted` text as a plain one.
//!
//! Part of [`super`]'s one expression checker, split across this directory so
//! a session editing one rule does not carry the rest in context.

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_hir::interfaces::{ITERABLE, ITERATOR, KEYED_ITERABLE, KEYED_ITERATOR};

use crate::Env;
use crate::ty::{Ty, TypeId};

use super::assign::is_assignable;
use super::operators::types_are_disjoint;

/// Which of the two operators asks, for the words of the report.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// `$x is T`.
    Test,
    /// `$x as T`.
    Conversion,
}

/// Reports [`code::E_TYPE_ARGUMENTS_NOT_CHECKED`] at the first generic class
/// inside `target` whose type arguments `subject` does not prove, and answers
/// whether it reported.
///
/// `target` is walked where the run-time test walks a value: the members of a
/// union and of an intersection, an array's element, a shape's fields and the
/// argument of `class<T>`. A written signature is not walked, because its test
/// compares the function's own declared types.
///
/// **What it costs:** nothing at run time. A target with no generic class in it
/// ends after one walk of its type.
pub(crate) fn reject_unproven_type_arguments(
    subject: TypeId,
    target: TypeId,
    span: Span,
    asked: Asked,
    env: &mut Env<'_>,
) -> bool {
    if !names_type_arguments(target, env) {
        return false;
    }
    let Some(part) = unproven_part(subject, target, env) else {
        return false;
    };
    let described = env.interner.describe(part);
    let (headline, label) = match asked {
        Asked::Test => (
            format!("`is` cannot check the type arguments of `{described}`"),
            "tested here",
        ),
        Asked::Conversion => (
            format!("`as` cannot check the type arguments of `{described}`"),
            "converted here",
        ),
    };
    let help = match erased_form(part, env) {
        Some(erased) => format!(
            "an object does not keep its type arguments while the program runs. Write \
             `{erased}`, and check each value you read from it"
        ),
        None => format!(
            "an object does not keep its type arguments while the program runs. Declare the \
             variable, parameter or property that has this value as `{described}`"
        ),
    };
    env.diags.report(
        Diagnostic::error(code::E_TYPE_ARGUMENTS_NOT_CHECKED, headline)
            .with_primary(span, label)
            .with_help(help),
    );
    true
}

/// Whether [`unproven_part`]'s walk of `target` meets a class with type
/// arguments.
fn names_type_arguments(target: TypeId, env: &Env<'_>) -> bool {
    match env.interner.get(target) {
        Ty::Class(_, args) => !args.is_empty(),
        Ty::Array(inner, _) | Ty::ClassRef(inner) => names_type_arguments(*inner, env),
        Ty::Union(members) | Ty::Intersection(members) => {
            members.iter().any(|&m| names_type_arguments(m, env))
        }
        Ty::Shape(fields) => fields.iter().any(|f| names_type_arguments(f.ty, env)),
        _ => false,
    }
}

/// The first generic class inside `target` that a value of `subject` could be
/// by its class alone, at type arguments `subject` does not prove.
///
/// Each part of `target` is compared with the same part of `subject`, and with
/// `mixed` where `subject` does not show that part. Each member of a union
/// subject is compared alone, because a value is one of them.
fn unproven_part(subject: TypeId, target: TypeId, env: &mut Env<'_>) -> Option<TypeId> {
    if let Ty::Union(members) = env.interner.get(subject).clone() {
        return members
            .iter()
            .find_map(|&member| unproven_part(member, target, env));
    }
    match env.interner.get(target).clone() {
        Ty::Union(members) | Ty::Intersection(members) => {
            return members
                .iter()
                .find_map(|&member| unproven_part(subject, member, env));
        }
        _ => {}
    }
    // A type that already failed has its own report. A value the declared types
    // prove, or one that can never pass the test, leaves nothing to check.
    // Assignability keeps the marks, so an `Iterator<tainted string>` does not
    // prove an `Iterator<string>`.
    if env.interner.is_error(subject)
        || (types_are_disjoint(subject, target, env) && !names_a_class(subject, target, env))
        || is_assignable(subject, target, env.interner, env.graph, env.signatures)
    {
        return None;
    }
    let unknown = env.interner.mixed();
    match env.interner.get(target).clone() {
        Ty::Array(element, _) => {
            let from = match env.interner.get(subject) {
                Ty::Array(from, _) => *from,
                _ => unknown,
            };
            unproven_part(from, element, env)
        }
        Ty::ClassRef(class) => {
            let from = match env.interner.get(subject) {
                Ty::ClassRef(from) => *from,
                _ => unknown,
            };
            unproven_part(from, class, env)
        }
        Ty::Shape(fields) => fields.iter().find_map(|field| {
            let from = declared_field(subject, &field.name, env).unwrap_or(unknown);
            unproven_part(from, field.ty, env)
        }),
        Ty::Class(qname, args) if !args.is_empty() => {
            let only_mixed = args.iter().all(|&arg| arg == unknown);
            if only_mixed && qname.is_reserved_global_interface() {
                return None;
            }
            (!proven_by_counterpart(subject, &qname, &args, env)).then_some(target)
        }
        _ => None,
    }
}

/// Whether `subject` is text and `target` a `class<T>`: the one conversion
/// between two types with no value in common that a generic class can be in
/// (`rule:types/class-reference`).
fn names_a_class(subject: TypeId, target: TypeId, env: &mut Env<'_>) -> bool {
    let string = env.interner.string();
    matches!(env.interner.get(target), Ty::ClassRef(_)) && !types_are_disjoint(subject, string, env)
}

/// The type `subject` declares for the field `name`, or `None` where it says
/// nothing about one.
fn declared_field(subject: TypeId, name: &str, env: &mut Env<'_>) -> Option<TypeId> {
    match env.interner.get(subject).clone() {
        Ty::Shape(fields) => fields.iter().find(|f| f.name == name).map(|f| f.ty),
        Ty::Class(qname, args) => {
            let declared =
                crate::signatures::resolve_property(&qname, name, env.signatures, env.graph)?;
            Some(crate::generics::with_class_args(
                &qname,
                &args,
                declared,
                env.interner,
            ))
        }
        _ => None,
    }
}

/// Whether `subject` is the other half of `qname`'s iteration pair at the same
/// arguments: an `Iterable<Row>` that is also an `Iterator` is an
/// `Iterator<Row>`, because no class has the two at different types
/// ([`crate::conformance::check_iteration_pairs`]).
fn proven_by_counterpart(
    subject: TypeId,
    qname: &QName,
    args: &[TypeId],
    env: &mut Env<'_>,
) -> bool {
    if !qname.is_reserved_global_interface() {
        return false;
    }
    let other = match qname.short_name() {
        ITERABLE => ITERATOR,
        ITERATOR => ITERABLE,
        KEYED_ITERABLE => KEYED_ITERATOR,
        KEYED_ITERATOR => KEYED_ITERABLE,
        _ => return false,
    };
    let other = env
        .interner
        .generic_class(QName::parse(other), args.to_vec());
    is_assignable(subject, other, env.interner, env.graph, env.signatures)
}

/// `part` with `mixed` for each argument, where that is a test the checker
/// accepts from every subject. A `Core` collection has none: a write through
/// such a view would store a value its other readers take for another type.
fn erased_form(part: TypeId, env: &mut Env<'_>) -> Option<String> {
    let Ty::Class(qname, args) = env.interner.get(part).clone() else {
        return None;
    };
    if !qname.is_reserved_global_interface() {
        return None;
    }
    let mixed = vec![env.interner.mixed(); args.len()];
    let erased = env.interner.generic_class(qname, mixed);
    Some(env.interner.describe(erased))
}
