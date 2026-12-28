//! `Core\Ldap`'s writing half: `Ldap\Connection`'s `add`, `modify`, `delete`, `rename`, `setPassword`, `changePassword` and `hasValue`, and the `Ldap\Change` values `modify` takes
//!
//! `rule:core-classes/ldap-search-pages-and-never-follows-a-referral` and
//! `rule:security/ldap-cleartext-bind-is-granted-per-host`. [`modify`] sends one Modify request, so the server
//! applies every change in order or none of them. [`rename`] reads both DNs
//! and leaves [`nvs_ldap::Connection::rename`] to send the new first level,
//! and the new parent only where it differs. [`set_password`] and
//! [`change_password`] write AD's `unicodePwd` and are refused before
//! anything is sent on a connection without TLS, whatever the cleartext
//! grant says. Every write but [`compare`] throws `ReadOnly` before anything
//! is sent on a connection to a Global Catalog, port 3268 or 3269, which
//! [`nvs_ldap::Connection`] checks because it holds the URL.
//! [`compare`] lives here because it sends one value in the form a write does.
//!
//! **An `Ldap\Change` is a value**: its kind, its attribute and the `mixed`
//! value it was given, unencoded. The value is encoded when `modify` sends it,
//! because an `Instant` takes one of two forms, and only the connection's
//! schema says which.
//!
//! **A value is written in the form it is read**
//! (`rule:core-classes/ldap-value-types`), so what a typed reader on
//! `Ldap\Entry` returns can be written back unchanged. [`encoded`] is the
//! table: a `string` or `bytes` as it is, an `int` in decimal, a `bool` as
//! `TRUE`/`FALSE`, a `Core\Uuid` in AD's GUID byte order, an `Ldap\Sid` in
//! its binary form, a `Dn` as its text, an `Instant` as a GeneralizedTime
//! where the schema gives the attribute that syntax and as a FILETIME
//! otherwise, a `Duration` as AD's negative interval, a flag object as its
//! 32 bits, and an `Entry::AccountType` case as its number. A list is one value
//! per element. Anything else is the program's own mistake, a `LogicError`.

use nvs_runtime::{Ctx, Fault, Tag, ThrownClass, Value};

use super::search::retained;
use super::{
    ACCOUNT_FLAGS, AUTHENTICATE, CHANGE, CHANGE_ATTRIBUTE_AT, CHANGE_KIND_AT, CHANGE_NAME,
    CHANGE_VALUE_AT, CONNECTION, CONNECTION_HANDLE_AT, DN, DN_TEXT_AT, FLAGS_BITS_AT, GROUP_TYPE,
    SID, SID_BYTES_AT, fault_of, held,
};
use crate::http::{copy_of, text_copy_of};

/// `Core\Ldap\Connection::add`, as its errors spell it.
pub const ADD: &str = r"Core\Ldap\Connection::add";
/// `Core\Ldap\Connection::modify`, as its errors spell it.
pub const MODIFY: &str = r"Core\Ldap\Connection::modify";
/// `Core\Ldap\Connection::delete`, as its errors spell it.
pub const DELETE: &str = r"Core\Ldap\Connection::delete";
/// `Core\Ldap\Connection::rename`, as its errors spell it.
pub const RENAME: &str = r"Core\Ldap\Connection::rename";
/// `Core\Ldap\Connection::setPassword`, as its errors spell it.
pub const SET_PASSWORD: &str = r"Core\Ldap\Connection::setPassword";
/// `Core\Ldap\Connection::changePassword`, as its errors spell it.
pub const CHANGE_PASSWORD: &str = r"Core\Ldap\Connection::changePassword";
/// `Core\Ldap\Connection::hasValue`, as its errors spell it.
pub const COMPARE: &str = r"Core\Ldap\Connection::hasValue";

/// `Core\Ldap\Connection::modify`'s body: `changes` applied to the entry at
/// `dn` in one request.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports, after which no change
/// was applied.
pub fn modify(
    ctx: &mut Ctx,
    key: u64,
    dn: &str,
    changes: &[nvs_ldap::Change],
) -> Result<(), Fault> {
    held(ctx, key, MODIFY)?
        .ready()
        .modify(dn, changes)
        .map_err(|error| fault_of(MODIFY, &error))
}

/// `Core\Ldap\Connection::add`'s body: a new entry at `dn` with `attributes`.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports.
pub fn add(
    ctx: &mut Ctx,
    key: u64,
    dn: &str,
    attributes: &[nvs_ldap::Attribute],
) -> Result<(), Fault> {
    held(ctx, key, ADD)?
        .ready()
        .add(dn, attributes)
        .map_err(|error| fault_of(ADD, &error))
}

/// `Core\Ldap\Connection::delete`'s body: the entry at `dn` deleted.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports.
pub fn delete(ctx: &mut Ctx, key: u64, dn: &str) -> Result<(), Fault> {
    held(ctx, key, DELETE)?
        .ready()
        .delete(dn)
        .map_err(|error| fault_of(DELETE, &error))
}

/// `Core\Ldap\Connection::rename`'s body: the entry at `from` renamed, and
/// moved where `to` has another parent.
///
/// # Errors
///
/// A `LogicError` for text that is not a DN, [`held`]'s, and every failure
/// the server reports.
pub fn rename(ctx: &mut Ctx, key: u64, from: &str, to: &str) -> Result<(), Fault> {
    let parsed = |text: &str| {
        nvs_ldap::Dn::parse(text).map_err(|error| {
            Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{RENAME}: `{text}` is not a DN: {error}",
                    text = nvs_runtime::quoted(text)
                ),
            )
        })
    };
    let (from, to) = (parsed(from)?, parsed(to)?);
    held(ctx, key, RENAME)?
        .ready()
        .rename(&from, &to)
        .map_err(|error| fault_of(RENAME, &error))
}

/// `Core\Ldap\Connection::setPassword`'s body: the password of the account
/// at `dn` reset to `password`.
///
/// # Errors
///
/// [`held`]'s, `EncryptionRequired` on a connection without TLS before
/// anything is sent, `PasswordPolicy` for a password the domain does not
/// accept, and every other failure the server reports.
pub fn set_password(ctx: &mut Ctx, key: u64, dn: &str, password: &str) -> Result<(), Fault> {
    held(ctx, key, SET_PASSWORD)?
        .ready()
        .set_password(dn, password)
        .map_err(|error| fault_of(SET_PASSWORD, &error))
}

/// `Core\Ldap\Connection::changePassword`'s body: the password of the
/// account at `dn` changed from `old` to `new` in one request.
///
/// # Errors
///
/// As [`set_password`].
pub fn change_password(
    ctx: &mut Ctx,
    key: u64,
    dn: &str,
    old: &str,
    new: &str,
) -> Result<(), Fault> {
    held(ctx, key, CHANGE_PASSWORD)?
        .ready()
        .change_password(dn, old, new)
        .map_err(|error| fault_of(CHANGE_PASSWORD, &error))
}

/// `Core\Ldap\Connection::hasValue`'s body: whether the entry at `dn` has
/// `value` under `attribute`, as the server's matching rule for the
/// attribute decides.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports, such as
/// `NoSuchObject` for an entry that does not exist.
pub fn compare(
    ctx: &mut Ctx,
    key: u64,
    dn: &str,
    attribute: &str,
    value: &[u8],
) -> Result<bool, Fault> {
    held(ctx, key, COMPARE)?
        .ready()
        .compare(dn, attribute, value)
        .map_err(|error| fault_of(COMPARE, &error))
}

/// The error for a value [`encoded`] has no form for.
fn not_writable(member: &str, attribute: &str, what: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{member}: a value of `{attribute}` is {what}, which LDAP cannot store. Give a \
             `string`, `bytes`, `int`, `bool`, `Uuid`, `Sid`, `Dn`, `Instant`, `Duration` or \
             flag object, or a list of them",
            attribute = nvs_runtime::quoted(attribute)
        ),
    )
}

/// The values `value` writes under `attribute`, one per element of a list,
/// in the form a reader on `Ldap\Entry` reads back. `null` writes none.
///
/// # Errors
///
/// A `LogicError` for a value with no LDAP form, and [`super::schema`]'s for
/// an `Instant`, whose form the schema chooses.
pub(super) fn encoded(
    ctx: &mut Ctx,
    key: u64,
    attribute: &str,
    value: Value,
    member: &str,
) -> Result<Vec<Vec<u8>>, Fault> {
    if matches!(value.tag(), Some(Tag::Null)) {
        return Ok(Vec::new());
    }
    let Some(array) = value.array_ptr() else {
        return Ok(vec![one_encoded(ctx, key, attribute, value, member)?]);
    };
    let list = crate::arr::borrowed(array);
    let mut out = super::list_for(list.count(), member)?;
    let mut at = list.next_slot(0);
    while let Some(slot) = at {
        let element = list.value_at(slot).unwrap_or_else(Value::null);
        if element.array_ptr().is_some() || matches!(element.tag(), Some(Tag::Null)) {
            let what = if element.array_ptr().is_some() {
                "a list inside a list"
            } else {
                "`null` inside a list"
            };
            return Err(not_writable(member, attribute, what));
        }
        let one = one_encoded(ctx, key, attribute, element, member)?;
        // A long value asked before its copy. This counts the many short ones.
        nvs_runtime::affordable(Some(one.len()), member)?;
        out.push(one);
        at = list.next_slot(slot + 1);
    }
    Ok(out)
}

/// The one value `value` writes, which is not a list and not `null`.
fn one_encoded(
    ctx: &mut Ctx,
    key: u64,
    attribute: &str,
    value: Value,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    if let Some(bytes) = value.as_str_bytes().or_else(|| value.as_bytes()) {
        return copy_of(bytes, member);
    }
    match value.tag() {
        Some(Tag::Bool) => {
            let on = value.as_bool().unwrap_or_default();
            return Ok(nvs_ldap::value::boolean_text(on).as_bytes().to_vec());
        }
        Some(Tag::Int) => {
            return Ok(value.as_int().unwrap_or_default().to_string().into_bytes());
        }
        Some(Tag::Uint) => {
            return Ok(value.as_uint().unwrap_or_default().to_string().into_bytes());
        }
        // A class value is written as the class name.
        Some(Tag::Class) => {
            return Ok(value.named_class().unwrap_or_default().as_bytes().to_vec());
        }
        _ => {}
    }
    if crate::instance::is_instance(value, &DN) {
        return slot_bytes(value, &DN, DN_TEXT_AT, member);
    }
    if crate::instance::is_instance(value, &SID) {
        return slot_bytes(value, &SID, SID_BYTES_AT, member);
    }
    for class in [&ACCOUNT_FLAGS, &GROUP_TYPE] {
        if crate::instance::is_instance(value, class) {
            let receiver = crate::instance::receiver(value, class, member)?;
            let bits = crate::instance::slot(receiver, FLAGS_BITS_AT)
                .as_int()
                .unwrap_or_default();
            return Ok(nvs_ldap::value::flag_text(bits).into_bytes());
        }
    }
    if crate::instance::is_instance(value, &crate::uuid::CLASS) {
        let octets = crate::uuid::uuid_of(&[value], 0, member)?.into_bytes();
        // AD stores a GUID with its first three groups little-endian, and the
        // swap is its own inverse.
        let guid = nvs_ldap::value::uuid_from_guid(&octets)
            .map_err(|error| Fault::fatal(format!("{member}: {error}")))?;
        return Ok(guid.to_vec());
    }
    if crate::instance::is_instance(value, &crate::time::DURATION) {
        let nanos = crate::time::nanos_of(&[value], 0, member)?;
        return Ok(nvs_ldap::value::interval_text(nanos).into_bytes());
    }
    if crate::instance::is_instance(value, &crate::time::INSTANT) {
        let at = crate::time::instant_of(&[value], 0, member)?;
        let schema = super::schema(ctx, key, member)?;
        if schema.syntax(attribute) == nvs_ldap::Syntax::GeneralizedTime {
            return Ok(at.strftime("%Y%m%d%H%M%S%.fZ").to_string().into_bytes());
        }
        return nvs_ldap::value::filetime_text(at.as_nanosecond())
            .map(String::into_bytes)
            .ok_or_else(|| not_writable(member, attribute, "an `Instant` before the year 1601"));
    }
    Err(not_writable(
        member,
        attribute,
        match value.tag() {
            Some(Tag::Float) => "a `float`",
            Some(Tag::Decimal) => "a `decimal`",
            _ => "an object",
        },
    ))
}

/// The text or bytes in slot `at` of a `class` instance.
fn slot_bytes(
    value: Value,
    class: &'static crate::registry::CoreClass,
    at: usize,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let receiver = crate::instance::receiver(value, class, member)?;
    let held = crate::instance::slot(receiver, at);
    let octets = held.as_str_bytes().or_else(|| held.as_bytes());
    copy_of(octets.unwrap_or_default(), member)
}

/// The key of the `Ldap\Connection` receiver in `args[0]`.
fn connection_key(args: &[Value], member: &str) -> Result<u64, Fault> {
    let receiver = crate::instance::receiver(args[0], &CONNECTION, member)?;
    crate::instance::slot(receiver, CONNECTION_HANDLE_AT)
        .as_uint()
        .ok_or_else(|| {
            // Unreachable from source: only this module's siblings build a connection.
            Fault::fatal(format!("{member} expected a `uint` in its `handle` slot"))
        })
}

/// The DN argument in `args[at]`, which may not be `null`.
fn dn_at(args: &[Value], at: usize, member: &str) -> Result<String, Fault> {
    super::dn::dn_arg(args[at], member)?.ok_or_else(|| {
        // Unreachable from source: the parameter is not nullable.
        Fault::fatal(format!("{member} expected a `Dn` or a `string`"))
    })
}

/// The attribute name a write was given, checked.
fn attribute_name(value: Value, member: &str) -> Result<String, Fault> {
    let name = value.as_text().ok_or_else(|| {
        // Unreachable from source: the parameter or the key is a `string`.
        Fault::fatal(format!("{member} expected a `string` attribute name"))
    })?;
    checked_attribute_name(name, member)
}

/// A copy of `name`, which must be an attribute name.
fn checked_attribute_name(name: &str, member: &str) -> Result<String, Fault> {
    if !nvs_ldap::is_attribute_description(name) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{member}: `{name}` is not an attribute name. A name starts with a letter and \
                 has only letters, digits and `-`, such as `sAMAccountName`",
                name = nvs_runtime::quoted(name)
            ),
        ));
    }
    text_copy_of(name, member)
}

/// The `Ldap\Change` a static member builds.
fn change(args: &[Value], kind: i64, member: &str) -> Result<Value, Fault> {
    let attribute = attribute_name(args[0], &format!("{CHANGE_NAME}::{member}"))?;
    let value = if args.len() > 1 {
        retained(args[1])
    } else {
        Value::null()
    };
    Ok(crate::instance::build(
        &CHANGE,
        [Value::int(kind), Value::text(&attribute), value],
    ))
}

/// The kinds an `Ldap\Change` keeps in its `kind` slot.
const ADD_KIND: i64 = 0;
const REMOVE_KIND: i64 = 1;
const REPLACE_KIND: i64 = 2;

nvs_runtime::nvs_helper! {
    /// `Change::add(string $attribute, mixed $value): Change` — adds the values.
    fn nvs_core_ldap_change_add(_ctx, args: [2]) {
        change(args, ADD_KIND, "add")
    }
}

nvs_runtime::nvs_helper! {
    /// `Change::remove(string $attribute, mixed $value): Change` — removes the values.
    fn nvs_core_ldap_change_remove(_ctx, args: [2]) {
        change(args, REMOVE_KIND, "remove")
    }
}

nvs_runtime::nvs_helper! {
    /// `Change::removeAll(string $attribute): Change` — removes every value,
    /// which is a remove with no values.
    fn nvs_core_ldap_change_remove_all(_ctx, args: [1]) {
        change(args, REMOVE_KIND, "removeAll")
    }
}

nvs_runtime::nvs_helper! {
    /// `Change::replace(string $attribute, mixed $value): Change` — replaces
    /// every value, and removes the attribute for `null` or an empty list.
    fn nvs_core_ldap_change_replace(_ctx, args: [2]) {
        change(args, REPLACE_KIND, "replace")
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->modify(Dn|string $dn, array<Change> $changes): void` —
    /// [`modify`], each change's value encoded by [`encoded`].
    fn nvs_core_ldap_connection_modify(ctx, args: [3]) {
        let key = connection_key(args, "modify")?;
        let dn = dn_at(args, 1, MODIFY)?;
        let Some(array) = args[2].array_ptr() else {
            // Unreachable from source: the parameter is an `array<Change>`.
            return Err(Fault::fatal(format!("{MODIFY} expected an `array<Change>`")));
        };
        let list = crate::arr::borrowed(array);
        let mut changes = super::list_for(list.count(), MODIFY)?;
        let mut at = list.next_slot(0);
        while let Some(slot) = at {
            let element = list.value_at(slot).unwrap_or_else(Value::null);
            let receiver = crate::instance::receiver(element, &CHANGE, "modify")?;
            let kind = match crate::instance::slot(receiver, CHANGE_KIND_AT).as_int() {
                Some(ADD_KIND) => nvs_ldap::ChangeKind::Add,
                Some(REMOVE_KIND) => nvs_ldap::ChangeKind::Remove,
                _ => nvs_ldap::ChangeKind::Replace,
            };
            let name = crate::instance::slot(receiver, CHANGE_ATTRIBUTE_AT);
            let attribute = text_copy_of(name.as_text().unwrap_or_default(), MODIFY)?;
            let value = crate::instance::slot(receiver, CHANGE_VALUE_AT);
            let values = encoded(ctx, key, &attribute, value, MODIFY)?;
            if values.is_empty() && kind == nvs_ldap::ChangeKind::Add {
                return Err(not_writable(MODIFY, &attribute, "`null` or an empty list in `Change::add`"));
            }
            changes.push(nvs_ldap::Change { kind, attribute, values });
            at = list.next_slot(slot + 1);
        }
        if changes.is_empty() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!("{MODIFY}: the list of changes is empty"),
            ));
        }
        super::traced(ctx, key, MODIFY, |ctx| modify(ctx, key, &dn, &changes))?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->add(Dn|string $dn, array<string, mixed> $attributes): void`
    /// — [`add`], each value encoded by [`encoded`].
    fn nvs_core_ldap_connection_add(ctx, args: [3]) {
        let key = connection_key(args, "add")?;
        let dn = dn_at(args, 1, ADD)?;
        let Some(array) = args[2].array_ptr() else {
            // Unreachable from source: the parameter is an array.
            return Err(Fault::fatal(format!("{ADD} expected an array of attributes")));
        };
        let map = crate::arr::borrowed(array);
        let mut attributes = super::list_for(map.count(), ADD)?;
        let mut at = map.next_slot(0);
        while let Some(slot) = at {
            at = map.next_slot(slot + 1);
            let value = map.value_at(slot).unwrap_or_else(Value::null);
            // An array key is a `string`, so it is UTF-8 and nothing is copied here.
            let name = match map.slot_key(slot) {
                Some(nvs_runtime::SlotKey::Str(key)) => {
                    checked_attribute_name(&String::from_utf8_lossy(key.as_bytes()), ADD)?
                }
                Some(nvs_runtime::SlotKey::Index(index)) => {
                    checked_attribute_name(&index.to_string(), ADD)?
                }
                None => continue,
            };
            let values = encoded(ctx, key, &name, value, ADD)?;
            if values.is_empty() {
                return Err(not_writable(ADD, &name, "`null` or an empty list"));
            }
            attributes.push(nvs_ldap::Attribute { name, values });
        }
        super::traced(ctx, key, ADD, |ctx| add(ctx, key, &dn, &attributes))?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->delete(Dn|string $dn): void` — [`delete`].
    fn nvs_core_ldap_connection_delete(ctx, args: [2]) {
        let key = connection_key(args, "delete")?;
        let dn = dn_at(args, 1, DELETE)?;
        super::traced(ctx, key, DELETE, |ctx| delete(ctx, key, &dn))?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->rename(Dn|string $from, Dn|string $to): void` — [`rename`].
    fn nvs_core_ldap_connection_rename(ctx, args: [3]) {
        let key = connection_key(args, "rename")?;
        let from = dn_at(args, 1, RENAME)?;
        let to = dn_at(args, 2, RENAME)?;
        super::traced(ctx, key, RENAME, |ctx| rename(ctx, key, &from, &to))?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->setPassword(Dn|string $dn, secret tainted string $password): void`
    /// — [`set_password`].
    fn nvs_core_ldap_connection_set_password(ctx, args: [3]) {
        let key = connection_key(args, "setPassword")?;
        let dn = dn_at(args, 1, SET_PASSWORD)?;
        let password = password_at(args, 2, SET_PASSWORD)?;
        super::traced(ctx, key, SET_PASSWORD, |ctx| set_password(ctx, key, &dn, password))?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->changePassword(Dn|string $dn, secret tainted string $old,
    /// secret tainted string $new): void` — [`change_password`].
    fn nvs_core_ldap_connection_change_password(ctx, args: [4]) {
        let key = connection_key(args, "changePassword")?;
        let dn = dn_at(args, 1, CHANGE_PASSWORD)?;
        let old = password_at(args, 2, CHANGE_PASSWORD)?;
        let new = password_at(args, 3, CHANGE_PASSWORD)?;
        super::traced(ctx, key, CHANGE_PASSWORD, |ctx| {
            change_password(ctx, key, &dn, old, new)
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->authenticate(tainted string $login, secret tainted string
    /// $password): void` — [`super::authenticate`].
    fn nvs_core_ldap_connection_authenticate(ctx, args: [3]) {
        let key = connection_key(args, "authenticate")?;
        let login = args[1].as_text().ok_or_else(|| {
            // Unreachable from source: the parameter is a `string`.
            Fault::fatal(format!("{AUTHENTICATE} expected a `string` login"))
        })?;
        let password = password_at(args, 2, AUTHENTICATE)?;
        super::traced(ctx, key, AUTHENTICATE, |ctx| {
            super::authenticate(ctx, key, login, password)
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->hasValue(Dn|string $dn, string $attribute, mixed $value): bool`
    /// — [`compare`], the value encoded by [`encoded`] as a write would send
    /// it. A comparison takes exactly one value, so `null` and a list are the
    /// program's mistake.
    fn nvs_core_ldap_connection_has_value(ctx, args: [4]) {
        let key = connection_key(args, "hasValue")?;
        let dn = dn_at(args, 1, COMPARE)?;
        let attribute = attribute_name(args[2], COMPARE)?;
        let what = if args[3].array_ptr().is_some() {
            Some("a list")
        } else if matches!(args[3].tag(), Some(Tag::Null)) {
            Some("`null`")
        } else {
            None
        };
        if let Some(what) = what {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!("{COMPARE}: the value of `{attribute}` is {what}. Compare one value at a time", attribute = nvs_runtime::quoted(&attribute)),
            ));
        }
        let value = one_encoded(ctx, key, &attribute, args[3], COMPARE)?;
        let equal = super::traced(ctx, key, COMPARE, |ctx| compare(ctx, key, &dn, &attribute, &value))?;
        Ok(Value::bool(equal))
    }
}

/// The password argument in `args[at]`, borrowed: a visitor chose its length.
fn password_at<'a>(args: &'a [Value], at: usize, member: &str) -> Result<&'a str, Fault> {
    args[at].as_text().ok_or_else(|| {
        // Unreachable from source: the parameter is a `string`.
        Fault::fatal(format!("{member} expected a `string` password"))
    })
}

/// The address of one of this module's symbols, or `None` for a symbol that
/// belongs to another module. See [`crate::address`].
pub(super) fn address(symbol: &str) -> Option<nvs_runtime::Borrowed> {
    Some(match symbol {
        "nvs_core_ldap_change_add" => nvs_core_ldap_change_add::ENTRY,
        "nvs_core_ldap_change_remove" => nvs_core_ldap_change_remove::ENTRY,
        "nvs_core_ldap_change_remove_all" => nvs_core_ldap_change_remove_all::ENTRY,
        "nvs_core_ldap_change_replace" => nvs_core_ldap_change_replace::ENTRY,
        "nvs_core_ldap_connection_modify" => nvs_core_ldap_connection_modify::ENTRY,
        "nvs_core_ldap_connection_add" => nvs_core_ldap_connection_add::ENTRY,
        "nvs_core_ldap_connection_delete" => nvs_core_ldap_connection_delete::ENTRY,
        "nvs_core_ldap_connection_rename" => nvs_core_ldap_connection_rename::ENTRY,
        "nvs_core_ldap_connection_set_password" => nvs_core_ldap_connection_set_password::ENTRY,
        "nvs_core_ldap_connection_change_password" => {
            nvs_core_ldap_connection_change_password::ENTRY
        }
        "nvs_core_ldap_connection_authenticate" => nvs_core_ldap_connection_authenticate::ENTRY,
        "nvs_core_ldap_connection_has_value" => nvs_core_ldap_connection_has_value::ENTRY,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{NvsArray, NvsStr, OwnedValue};

    use super::super::search;
    use super::*;
    use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in};

    /// `add` frees the text it makes of each attribute name, also where the
    /// name is refused. A refused name needs no server.
    #[test]
    fn add_keeps_no_attribute_name() {
        const ROUNDS: usize = 20;
        // A name with spaces is never one, and a long one makes a kept copy visible.
        let name = "not a name ".repeat(400);
        #[expect(
            unsafe_code,
            reason = "`build` returns a fresh object, and nothing else has its reference"
        )]
        let connection =
            unsafe { OwnedValue::from_raw(crate::instance::build(&CONNECTION, [Value::uint(1)])) };
        let dn = OwnedValue::text("CN=a,DC=example,DC=test");
        let mut attributes = NvsArray::new();
        attributes.set(NvsStr::new(name.as_bytes()), Value::int(1));
        let attributes = OwnedValue::from(attributes);
        let refuse = || {
            let mut ctx = Ctx::buffered();
            let args = [connection.get(), dn.get(), attributes.get()];
            nvs_runtime::call(nvs_core_ldap_connection_add::HELPER, &mut ctx, &args)
                .expect_err("the name is refused");
        };
        // The first call makes what the thread keeps for every later one.
        refuse();
        let before = nvs_runtime::budget::thread_live_bytes();
        for _ in 0..ROUNDS {
            refuse();
        }
        let kept = nvs_runtime::budget::thread_live_bytes() - before;
        assert!(
            kept < isize::try_from(name.len()).expect("a short name"),
            "{ROUNDS} refused calls keep {kept} bytes"
        );
    }

    /// A login and a password are borrowed from the arguments and never copied, the form Active
    /// Directory takes asks the memory limit, and so does each attribute name of `add`.
    // covers: Core\Ldap\Connection::authenticate, Core\Ldap\Connection::setPassword
    // covers: Core\Ldap\Connection::changePassword, Core\Ldap\Connection::add
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_login_a_password_and_a_name_stop_at_the_memory_limit() {
        // No connection is open under this handle, so each call ends before it would send.
        #[expect(
            unsafe_code,
            reason = "`build` returns a fresh object, and nothing else has its reference"
        )]
        let connection =
            unsafe { OwnedValue::from_raw(crate::instance::build(&CONNECTION, [Value::uint(1)])) };
        let connection = connection.get();
        let dn = OwnedValue::text("CN=a,DC=example,DC=test");
        let long = "a".repeat(8 << 20);
        let text = OwnedValue::text(&long);
        let mut names = NvsArray::new();
        names.set(NvsStr::new(long.as_bytes()), Value::int(1));
        let names = OwnedValue::from(names);
        let past = [
            (
                "authenticate",
                most_past_the_limit(
                    nvs_core_ldap_connection_authenticate::HELPER,
                    &[connection, text.get(), text.get()],
                ),
            ),
            (
                "setPassword",
                most_past_the_limit(
                    nvs_core_ldap_connection_set_password::HELPER,
                    &[connection, dn.get(), text.get()],
                ),
            ),
            (
                "changePassword",
                most_past_the_limit(
                    nvs_core_ldap_connection_change_password::HELPER,
                    &[connection, dn.get(), text.get(), text.get()],
                ),
            ),
            (
                "the stored form",
                most_past_the_limit_in(|_| drop(nvs_ldap::conn::unicode_pwd(&long))),
            ),
            (
                "add",
                most_past_the_limit(
                    nvs_core_ldap_connection_add::HELPER,
                    &[connection, dn.get(), names.get()],
                ),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `rule:core-classes/ldap-filter-is-a-value`: a filter on a long attribute name, and the
    /// nested form of `memberOf`, ask the memory limit before each copy.
    // covers: Core\Ldap\Filter::present, Core\Ldap\Ad::bitAnd
    // covers: Core\Ldap\Ad::bitOr, Core\Ldap\Ad::memberOf
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_filter_of_a_long_name_stops_at_the_memory_limit() {
        let long = OwnedValue::text(&"a".repeat(3 << 19));
        let past = [
            (
                "present",
                most_past_the_limit(search::nvs_core_ldap_filter_present::HELPER, &[long.get()]),
            ),
            (
                "bitAnd",
                most_past_the_limit(
                    search::nvs_core_ldap_ad_bit_and::HELPER,
                    &[long.get(), Value::int(2)],
                ),
            ),
            (
                "bitOr",
                most_past_the_limit(
                    search::nvs_core_ldap_ad_bit_or::HELPER,
                    &[long.get(), Value::int(2)],
                ),
            ),
            (
                "memberOf",
                most_past_the_limit(
                    search::nvs_core_ldap_ad_member_of::HELPER,
                    &[long.get(), Value::bool(true)],
                ),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A filter, its text, the `select` names and the values of a write ask
    /// the memory limit before they grow, also where many entries share one
    /// long item.
    // covers: Core\Ldap\Filter::all, Core\Ldap\Filter::equals
    // covers: Core\Ldap\Filter::toString, Core\Ldap\Filter::parse
    // covers: Core\Ldap\Connection::search, Core\Ldap\Connection::modify
    // covers: Core\Ldap\Dn::parse
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_filter_and_a_write_stop_at_the_memory_limit() {
        let made = |helper: nvs_runtime::Helper, args: &[Value]| {
            let answer = nvs_runtime::call(helper, &mut Ctx::buffered(), args)
                .expect("the filter is one the member builds");
            #[expect(unsafe_code, reason = "the call gave this test the one reference")]
            unsafe {
                OwnedValue::from_raw(answer)
            }
        };
        let list = |count: usize, item: &OwnedValue| {
            let mut list = NvsArray::new();
            for _ in 0..count {
                list.append(item.clone().into_raw());
            }
            OwnedValue::from(list)
        };
        let equals = search::nvs_core_ldap_filter_equals::HELPER;
        let all = search::nvs_core_ldap_filter_all::HELPER;
        let to_string = search::nvs_core_ldap_filter_to_string::HELPER;
        let name = OwnedValue::text("cn");
        let long = OwnedValue::text(&"a".repeat(512 << 10));
        let stars = OwnedValue::text(&"*".repeat(4 << 20));
        let present = made(search::nvs_core_ldap_filter_present::HELPER, &[name.get()]);
        let shared = list(64, &made(equals, &[name.get(), long.get()]));
        let many = made(all, &[list(1 << 16, &present).get()]);
        let escaped = made(equals, &[name.get(), stars.get()]);
        let text = OwnedValue::text(&format!("(&{})", "(a=*)".repeat(1 << 16)));
        let levels = OwnedValue::text(&["a=b"; 1 << 16].join(","));
        let texts = list(64, &long);
        let changes = [nvs_ldap::Change {
            kind: nvs_ldap::ChangeKind::Replace,
            attribute: "cn".to_owned(),
            values: vec![vec![b'a'; 512 << 10]; 16],
        }];
        let past = [
            ("all", most_past_the_limit(all, &[shared.get()])),
            (
                "equals",
                most_past_the_limit(equals, &[name.get(), stars.get()]),
            ),
            (
                "toString of many",
                most_past_the_limit(to_string, &[many.get()]),
            ),
            (
                "toString of an escaped value",
                most_past_the_limit(to_string, &[escaped.get()]),
            ),
            (
                "parse",
                most_past_the_limit(search::nvs_core_ldap_filter_parse::HELPER, &[text.get()]),
            ),
            (
                "Dn::parse",
                most_past_the_limit(
                    super::super::dn::nvs_core_ldap_dn_parse::HELPER,
                    &[levels.get()],
                ),
            ),
            (
                "select",
                most_past_the_limit_in(|_| drop(search::selected(&texts.get(), "test"))),
            ),
            (
                "values",
                most_past_the_limit_in(|ctx| drop(encoded(ctx, 0, "cn", texts.get(), "test"))),
            ),
            (
                "modify request",
                most_past_the_limit_in(|_| {
                    drop(nvs_ldap::proto::modify_request("CN=a", &changes));
                }),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }
}
