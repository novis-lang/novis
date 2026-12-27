//! `Core\Ldap\Dn` for a Novis program: a DN built from parts with each value escaped, read from text an operator wrote, or taken from an entry the server sent
//!
//! `rule:core-classes/ldap-dn-is-the-launderer`. The DN logic is
//! [`nvs_ldap::Dn`]'s, and every body here reads its arguments, calls it, and
//! builds what it returns.
//!
//! **A `Dn` is its RFC 4514 text**, one `string` slot written by
//! [`nvs_ldap::Dn::to_text`] and nothing else, so it always parses back. A
//! member that reads the parts parses the slot again. That costs a pass over a
//! short string per call, and keeps the value one slot wide.
//!
//! [`dn_arg`] reads every `Dn|string` parameter. The `string` arm is a sink,
//! so its text is sent as the program wrote it; the `Dn` arm sends the slot.

use nvs_runtime::{Fault, Tag, ThrownClass, Value};

use super::{DN, DN_NAME, DN_TEXT_AT};
use crate::http::text_copy_of;

/// A `Dn` value over `dn`.
pub(super) fn dn_value(dn: &nvs_ldap::Dn) -> Value {
    crate::instance::build(&DN, [Value::text(&dn.to_text())])
}

/// The [`nvs_ldap::Dn`] a `Dn` argument carries.
fn dn_of(value: Value, member: &str) -> Result<nvs_ldap::Dn, Fault> {
    let receiver = crate::instance::receiver(value, &DN, member)?;
    let held = crate::instance::slot(receiver, DN_TEXT_AT);
    held.as_text()
        .and_then(|text| nvs_ldap::Dn::parse(text).ok())
        .ok_or_else(|| {
            // Unreachable from source: only [`dn_value`] writes the slot.
            Fault::fatal(format!(
                "{DN_NAME}::{member} found a slot that `Dn::to_text` did not write"
            ))
        })
}

/// The DN text a `Dn|string` argument names, or `None` for the `null` an
/// omitted option passes.
pub(super) fn dn_arg(value: Value, member: &str) -> Result<Option<String>, Fault> {
    if matches!(value.tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    if let Some(text) = value.as_text() {
        return text_copy_of(text, member).map(Some);
    }
    let receiver = crate::instance::receiver(value, &DN, member)?;
    let held = crate::instance::slot(receiver, DN_TEXT_AT);
    held.as_text()
        .map(|text| text_copy_of(text, member))
        .transpose()
}

/// The `Dn` for the DN text an entry carries. The server wrote that text, so
/// one that does not parse is a protocol error.
pub(super) fn from_server(text: &str, member: &str) -> Result<Value, Fault> {
    let dn = nvs_ldap::Dn::parse(text).map_err(|error| {
        super::fault_of(
            member,
            &nvs_ldap::Error::new(
                nvs_ldap::Kind::Protocol,
                format!("the server sent a DN that is not RFC 4514 text: {error}"),
            ),
        )
    })?;
    Ok(dn_value(&dn))
}

/// The error for an attribute or a value [`nvs_ldap::Dn::of`] refused.
fn bad_part(member: &str, attribute: &str, error: nvs_ldap::PartError) -> Fault {
    let message = match error {
        nvs_ldap::PartError::Attribute => format!(
            "{member}: `{attribute}` is not an attribute name. A name starts with a letter and \
             has only letters, digits and `-`, such as `CN` or `OU`",
            attribute = nvs_runtime::quoted(attribute)
        ),
        nvs_ldap::PartError::EmptyValue | nvs_ldap::PartError::TooLarge => {
            format!("{member}: {error}")
        }
    };
    Fault::thrown_as(ThrownClass::Logic, message)
}

/// A `string` argument.
fn text_arg<'a>(value: &'a Value, member: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        // Unreachable from source: the parameter is a `string`.
        Fault::fatal(format!("{member} expected a `string`"))
    })
}

nvs_runtime::nvs_helper! {
    /// `Ldap\Dn::parse(string $text): Dn` — RFC 4514 text an operator wrote,
    /// read by [`nvs_ldap::Dn::parse`]. The parameter is a sink, so the text
    /// never came from a request.
    fn nvs_core_ldap_dn_parse(_ctx, args: [1]) {
        let member = r"Core\Ldap\Dn::parse";
        let dn = nvs_ldap::Dn::parse(text_arg(&args[0], member)?).map_err(|error| {
            Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}: the text stops being a DN at character {}: {}",
                    error.position, error.reason
                ),
            )
        })?;
        Ok(dn_value(&dn))
    }
}

nvs_runtime::nvs_helper! {
    /// `Ldap\Dn::of(string $attribute, tainted string $value): Dn` — the DN
    /// sink's launderer: the value is escaped as it is written, and the
    /// answer is a `Dn`, which only a DN parameter takes.
    fn nvs_core_ldap_dn_of(_ctx, args: [2]) {
        let member = r"Core\Ldap\Dn::of";
        let attribute = text_arg(&args[0], member)?;
        let dn = nvs_ldap::Dn::of(attribute, text_arg(&args[1], member)?)
            .map_err(|error| bad_part(member, attribute, error))?;
        Ok(dn_value(&dn))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->child(string $attribute, tainted string $value): Dn` — the DN
    /// sink's launderer, as `of` is, one level below the receiver.
    fn nvs_core_ldap_dn_child(_ctx, args: [3]) {
        let member = "child";
        let dn = dn_of(args[0], member)?;
        let attribute = text_arg(&args[1], member)?;
        let child = dn
            .child(attribute, text_arg(&args[2], member)?)
            .map_err(|error| bad_part(r"Core\Ldap\Dn->child", attribute, error))?;
        Ok(dn_value(&child))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->parent(): ?Dn` — the DN without its first level.
    fn nvs_core_ldap_dn_parent(_ctx, args: [1]) {
        let dn = dn_of(args[0], "parent")?;
        Ok(dn.parent().map_or_else(Value::null, |parent| dn_value(&parent)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->rdnAttribute(): string` — the first level's first attribute.
    fn nvs_core_ldap_dn_rdn_attribute(_ctx, args: [1]) {
        let dn = dn_of(args[0], "rdnAttribute")?;
        Ok(Value::text(&dn.rdn().first().attribute))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->rdnValue(): tainted string` — the first level's first value,
    /// unescaped.
    fn nvs_core_ldap_dn_rdn_value(_ctx, args: [1]) {
        let dn = dn_of(args[0], "rdnValue")?;
        Ok(Value::text(&dn.rdn().first().value))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->isWithin(Dn $other): bool` — [`nvs_ldap::Dn::is_within`].
    fn nvs_core_ldap_dn_is_within(_ctx, args: [2]) {
        let dn = dn_of(args[0], "isWithin")?;
        let other = dn_of(args[1], "isWithin")?;
        Ok(Value::bool(dn.is_within(&other)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$dn->toString(): tainted string` — the slot, which is already the
    /// RFC 4514 text.
    fn nvs_core_ldap_dn_to_string(_ctx, args: [1]) {
        crate::instance::read_slot(args, &DN, DN_TEXT_AT, "toString")
    }
}

/// The address of one of this module's symbols, or `None` for a symbol that
/// belongs to another module. See [`crate::address`].
pub(super) fn address(symbol: &str) -> Option<nvs_runtime::Borrowed> {
    Some(match symbol {
        "nvs_core_ldap_dn_parse" => nvs_core_ldap_dn_parse::ENTRY,
        "nvs_core_ldap_dn_of" => nvs_core_ldap_dn_of::ENTRY,
        "nvs_core_ldap_dn_child" => nvs_core_ldap_dn_child::ENTRY,
        "nvs_core_ldap_dn_parent" => nvs_core_ldap_dn_parent::ENTRY,
        "nvs_core_ldap_dn_rdn_attribute" => nvs_core_ldap_dn_rdn_attribute::ENTRY,
        "nvs_core_ldap_dn_rdn_value" => nvs_core_ldap_dn_rdn_value::ENTRY,
        "nvs_core_ldap_dn_is_within" => nvs_core_ldap_dn_is_within::ENTRY,
        "nvs_core_ldap_dn_to_string" => nvs_core_ldap_dn_to_string::ENTRY,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, OwnedValue};

    use super::*;
    use crate::tests::limit::most_past_the_limit;

    /// A member that builds or compares a DN asks the memory limit before it
    /// copies a value, which a request may choose the length of.
    // covers: Core\Ldap\Dn::of, Core\Ldap\Dn::child
    // covers: Core\Ldap\Dn::parent, Core\Ldap\Dn::isWithin
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_dn_of_a_long_value_stops_at_the_memory_limit() {
        let made = |helper: nvs_runtime::Helper, args: &[Value]| {
            let answer = nvs_runtime::call(helper, &mut Ctx::buffered(), args)
                .expect("the DN is one the member builds");
            #[expect(unsafe_code, reason = "the call gave this test the one reference")]
            unsafe {
                OwnedValue::from_raw(answer)
            }
        };
        let of = nvs_core_ldap_dn_of::HELPER;
        let child = nvs_core_ldap_dn_child::HELPER;
        let name = OwnedValue::text("CN");
        let short = OwnedValue::text("a");
        let long = OwnedValue::text(&"A".repeat(3 << 20));
        let base = made(of, &[name.get(), short.get()]);
        let top = made(of, &[name.get(), long.get()]);
        let below = made(child, &[top.get(), name.get(), short.get()]);
        let past = [
            ("of", most_past_the_limit(of, &[name.get(), long.get()])),
            (
                "child with a long value",
                most_past_the_limit(child, &[base.get(), name.get(), long.get()]),
            ),
            (
                "child of a long DN",
                most_past_the_limit(child, &[top.get(), name.get(), short.get()]),
            ),
            (
                "parent",
                most_past_the_limit(nvs_core_ldap_dn_parent::HELPER, &[below.get()]),
            ),
            (
                "isWithin",
                most_past_the_limit(
                    nvs_core_ldap_dn_is_within::HELPER,
                    &[below.get(), top.get()],
                ),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }
}
