//! `Core\Issue` — `rule:core-classes/derive-reports-every-field`'s one shape, and the `array<Issue>` a failed decode carries.
//!
//! ```php
//! type Core\Issue = {path: string, message: string};
//! ```
//!
//! # A shape, not a class
//!
//! That is what `rule:core-classes/derive-reports-every-field` writes, and it is the cheaper of the two: a shape needs
//! no registry row, no member table and no name a program has to import, and
//! `rule:types/shape-type` already
//! makes `{ path: string, message: string }` a type the checker compares
//! structurally. So `Core\Issue` exists as a *type* in
//! `nvs_types::error_lib::issue_shape` and as a *layout* in
//! [`crate::instance`]'s shape roster, and nowhere else.
//!
//! **The slot order is the sorted field order** — `message`, then `path` —
//! because `nvs_types::ty::TypeInterner::shape` canonicalizes a shape's fields
//! by name. [`FIELDS`] is this side of that agreement.
//!
//! # What it spends
//!
//! One object allocation per issue plus one array for the list, and **only on
//! the failing path**: `rule:core-classes/derive-reports-every-field`'s "the accumulator is allocated only when
//! the first issue is recorded" is honoured by nothing here running until a
//! member actually calls [`parse_error`] or [`parse_errors`]. A request that
//! decodes successfully allocates none of it.
//!
//! # Reading one back
//!
//! `$issue->path` is an ordinary field read: the checker resolves the name to
//! its slot in the sorted list above and `nvs-ir` reads that slot by index, so
//! the agreement [`FIELDS`] states is the only thing keeping the two sides
//! together. Reorder it and a program reads the wrong field rather than
//! failing to compile — which is why the order is stated here, in
//! `nvs_types::error_lib::issue_shape`'s interned type, and nowhere else.

use nvs_runtime::{Fault, NvsArray, ThrownClass, Value};

/// The descriptor name `crate::instance`'s shape roster registers this under.
///
/// It is the `$shape{…}` label `nvs_ir::lower::shape_class_label` mints for
/// [`FIELDS`], because `nvs_runtime::ClassDesc::is_shape` knows a shape by that
/// label alone: with it, `Core\Debug::render` and `Core\Json::encode` treat an
/// issue as the shape it is typed as.
pub(crate) const SHAPE: &str = "$shape{message,path}";

/// The shape's fields **in slot order**, which is sorted field-name order; see
/// this module's docs.
pub(crate) const FIELDS: &[&str] = &["message", "path"];

/// One `{path, message}` value.
///
/// `path` is a dotted path into the payload — `"address.city"`, `"tags.3"` —
/// and is empty for a failure that is about the document rather than a field
/// in it, which is what a syntax error is.
fn one(path: &str, message: &str) -> Value {
    crate::instance::shape(SHAPE, [Value::text(message), Value::text(path)])
}

/// An `array<Issue>` of every `(path, message)` in `issues`, in the order
/// given — `rule:core-classes/derive-reports-every-field`'s "in declaration order".
fn list<'a>(issues: impl IntoIterator<Item = (&'a str, &'a str)>) -> Value {
    let mut array = NvsArray::new();
    for (path, message) in issues {
        array.append(one(path, message));
    }
    Value::array(array)
}

/// The `ParseError` for one failure: `message` is the error's own text and the
/// text of its one issue, which is at `path`. An empty `path` means the whole
/// document.
#[track_caller]
pub(crate) fn parse_error(path: &str, message: String) -> Fault {
    let issues = list([(path, message.as_str())]);
    carrying(message, issues)
}

/// The `ParseError` with `message` and one issue per `(path, message)` of
/// `issues`, in the order given.
#[track_caller]
pub(crate) fn parse_errors<'a>(
    message: String,
    issues: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Fault {
    carrying(message, list(issues))
}

/// The `ParseError` with `message` and `issues`, which is a fresh [`list`].
/// It is private, so its two callers above are all of them.
#[track_caller]
fn carrying(message: String, issues: Value) -> Fault {
    #[expect(
        unsafe_code,
        reason = "`ParseError` declares `array<Issue>` for `ISSUES_SLOT`, which is what \
                  `list` builds, and this frame has its one reference. It is the only \
                  property the class adds to `Throwable`'s"
    )]
    unsafe {
        Fault::thrown_with_slots(
            ThrownClass::Parse,
            message,
            vec![(nvs_runtime::ISSUES_SLOT, issues)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::Tag;

    #[test]
    fn an_issue_holds_its_two_fields_in_the_sorted_slot_order() {
        let value = one("address.city", "required field missing");
        let ptr = value.obj_ptr().expect("an issue is an object");
        let message = crate::instance::slot(ptr, 0);
        let path = crate::instance::slot(ptr, 1);
        assert_eq!(message.as_str_bytes(), Some(&b"required field missing"[..]));
        assert_eq!(path.as_str_bytes(), Some(&b"address.city"[..]));
        #[expect(unsafe_code, reason = "this frame owns the one reference `one` built")]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    #[test]
    fn a_list_holds_one_entry_per_issue_in_order() {
        let value = list([("a", "first"), ("b", "second")]);
        assert_eq!(value.tag(), Some(Tag::Array));
        let ptr = value.array_ptr().expect("a list is an array");
        let array = crate::arr::borrowed(ptr);
        assert_eq!(array.count(), 2);
        #[expect(unsafe_code, reason = "this frame owns the one reference `list` built")]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }
}
