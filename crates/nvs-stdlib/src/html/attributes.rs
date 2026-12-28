//! `Core\Html::attributes` — `rule:core-classes/html-attributes`'s writer of a
//! map of attributes as one [`super::MARKUP`].
//!
//! The rule is the home of what is written and what is checked; this file is
//! the one pass that does both. [`written`] walks the map in order, and each
//! entry goes through [`attribute`]: the name is checked, the value becomes one
//! text, the text is checked for the attribute it is under, and it is written
//! escaped between double quotes by the code `Core\Html::escape` runs
//! (`nvs_render::html::escape_into`).
//!
//! **Which throw is which.** A name is always the program's own, so a bad one
//! is a `LogicError`. A value may come from data, so a bad `class`, `id` or
//! `style` value is a `RuntimeError`. A message never repeats the value,
//! because a value may be a visitor's text and a message reaches a log. It
//! names the attribute, the first wrong character and where it is.
//!
//! **A URL is never a throw.** A URL whose scheme is not on
//! [`super::SCHEMES`] leaves its attribute out, read by
//! [`super::scheme_allowed`], so a visitor's `javascript:` link costs the page
//! one attribute and never the request.
//!
//! **What it spends** (`rule:programs/memory-priority`): the answer's bytes,
//! and for a list its joined text, its entries and the set that finds a
//! repeated one. All of it is per call and freed when the call returns. Each
//! asks the request's memory limit before it grows, because an escaped text is
//! up to six times as long as its value, and one long text may be in many
//! entries.

use std::borrow::Cow;
use std::collections::HashSet;

use nvs_runtime::budget::{affords, affords_growth};
use nvs_runtime::{Fault, NvsArray, NvsStr, SlotKey, Tag, ThrownClass, Value};

use super::{MARKUP, MARKUP_NAME, scheme_allowed};
use crate::registry::{CoreTy, Qual};

/// The type of one value in the map:
/// `string|int|uint|float|bool|null|array<?string>`.
///
/// Its text arms are [`Qual::Launder`], and so is the list's element, so a
/// `tainted` value is admitted: it is escaped into the answer like every
/// other. A `tainted` name is not a value: `nvs_types::html_attributes` refuses
/// one written as a key at the call.
pub(super) const VALUE: CoreTy = CoreTy::Nullable(&CoreTy::Union(ARMS));

/// [`VALUE`]'s arms other than `null`.
const ARMS: &[CoreTy] = &[
    CoreTy::Text(Qual::Launder),
    CoreTy::Int,
    CoreTy::Uint,
    CoreTy::Float,
    CoreTy::Bool,
    CoreTy::Array(&CoreTy::Nullable(&CoreTy::Text(Qual::Launder))),
];

/// The type of one value in a set `mergeAttributes` reads and answers:
/// [`VALUE`] with its text [`Qual::Contagious`], because a merge launders
/// nothing. A `tainted` set gives a `tainted` map, and the escape is still
/// `attributes`'s.
pub(super) const MERGED_VALUE: CoreTy = CoreTy::Nullable(&CoreTy::Union(MERGED_ARMS));

/// [`MERGED_VALUE`]'s arms other than `null`.
const MERGED_ARMS: &[CoreTy] = &[
    CoreTy::Text(Qual::Contagious),
    CoreTy::Int,
    CoreTy::Uint,
    CoreTy::Float,
    CoreTy::Bool,
    CoreTy::Array(&CoreTy::Nullable(&CoreTy::Text(Qual::Contagious))),
];

/// The member's name, as every message starts.
const MEMBER: &str = r"Core\Html::attributes";

/// `mergeAttributes`'s name, as its messages start.
const MERGE: &str = r"Core\Html::mergeAttributes";

/// One key of a map written as a literal at a call to `attributes`, as the
/// checker reads it.
#[derive(Debug)]
pub enum LiteralKey<'a> {
    /// A string key: the attribute's name.
    Name(&'a str),
    /// An integer key, which is never an attribute name.
    Index(i64),
}

/// One value of a map written as a literal at a call to `attributes`, as the
/// checker reads it. Only what a check reads is kept.
#[derive(Debug)]
pub enum LiteralValue<'a> {
    /// A string literal.
    Text(&'a str),
    /// A list literal. An entry is `None` when it is `null` or not a literal.
    List(Vec<Option<&'a str>>),
    /// Any other value: a number, a bool, `null`, or a value only known at run
    /// time. No check of the value reads it.
    Other,
}

/// The message `attributes` throws for one entry of a literal map, or `None`
/// when the entry is valid. The checker reports it at compile time, so a
/// literal that would throw does not compile, with the message the run would
/// give. Each check is the one [`attribute`] runs, so the two cannot differ.
#[must_use]
pub fn literal_fault(key: &LiteralKey<'_>, value: &LiteralValue<'_>) -> Option<String> {
    let checked = match key {
        LiteralKey::Index(index) => Err(index_key(*index)),
        LiteralKey::Name(name) => literal_checked(name, value),
    };
    match checked {
        Ok(()) => None,
        Err(Fault::Thrown(_, message) | Fault::ThrownWithSlots(_, message, _)) => {
            Some(message.as_str().to_owned())
        }
        // Every check throws a `LogicError` or a `RuntimeError`, so no other
        // fault reaches here.
        Err(_) => None,
    }
}

/// [`literal_fault`]'s checks of one named entry, in [`attribute`]'s order.
fn literal_checked(name: &str, value: &LiteralValue<'_>) -> Result<(), Fault> {
    checked_name(name)?;
    let lower = name.to_ascii_lowercase();
    match (value, lower.as_str()) {
        (LiteralValue::Text(text), "class") => {
            for token in text.split_ascii_whitespace() {
                checked_class(token, "the `class` value", true)?;
            }
        }
        (LiteralValue::Text(text), "id") => checked_id(text, name)?,
        (LiteralValue::Text(text), "style") => {
            declarations(text, "the `style` value")?;
        }
        (LiteralValue::List(entries), "class") => {
            for entry in entries.iter().flatten() {
                checked_class(entry, "a `class` entry", false)?;
            }
        }
        (LiteralValue::List(entries), "style") => {
            for entry in entries.iter().flatten() {
                style_entry(entry)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The attributes whose value is a URL, lowercase.
const URL: &[&str] = &[
    "action",
    "background",
    "cite",
    "codebase",
    "data",
    "formaction",
    "href",
    "icon",
    "manifest",
    "ping",
    "poster",
    "src",
    "srcset",
    "xlink:href",
];

/// The URL attributes that hold several URLs, separated by spaces or commas.
const URL_LISTS: &[&str] = &["ping", "srcset"];

/// The attributes that take the words `true` and `false`, beside every
/// `aria-*` attribute.
const WORDED: &[&str] = &["contenteditable", "draggable", "spellcheck"];

nvs_runtime::nvs_helper! {
    /// `Core\Html::attributes(array $attributes, {allowAnyUrl?: bool}): Core\Html\Markup`
    /// — `rule:core-classes/html-attributes`.
    ///
    /// A launderer onto the HTML sink beside `Core\Html::escape`: every value
    /// is escaped into the answer, so the registry row marks the map's text
    /// [`Qual::Launder`]. What runs here is [`written`] and the lift into the
    /// carrier, one object per call, as `escape`'s is.
    fn nvs_core_html_attributes(ctx, args: [2]) {
        let any_url = args[1].as_bool() == Some(true);
        let text = written(ctx, args[0], any_url)?;
        if !affords(text.len()) {
            return Err(over(MEMBER));
        }
        Ok(crate::instance::build(&MARKUP, [Value::text(&text)]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Html::mergeAttributes(array ...$sets): array` —
    /// `rule:core-classes/html-attributes`.
    ///
    /// The variadic tail arrives as one array of the sets, in the order the
    /// call wrote them, and [`merged`] answers one new map.
    fn nvs_core_html_merge_attributes(ctx, args: [1]) {
        merged(ctx, args[0])
    }
}

/// Every attribute of `map`, written in the map's order.
///
/// A list may name one long text many times and write it once, so each loop
/// over values reads the deadline once per value, which costs one load.
fn written(ctx: &nvs_runtime::Ctx, map: Value, any_url: bool) -> Result<String, Fault> {
    let Some(pointer) = map.array_ptr() else {
        return Err(logic(format!("{MEMBER}: the attributes must be an array.")));
    };
    let array = crate::arr::borrowed(pointer);
    let mut out = String::new();
    let mut from = 0;
    while let Some(slot) = array.next_slot(from) {
        from = slot + 1;
        nvs_runtime::poll_deadline(ctx, MEMBER)?;
        let key = match array.slot_key(slot) {
            Some(SlotKey::Str(key)) => key,
            Some(SlotKey::Index(index)) => return Err(index_key(index)),
            None => continue,
        };
        let name = String::from_utf8_lossy(key.as_bytes());
        let value = array.value_at(slot).unwrap_or_else(Value::null);
        attribute(ctx, &mut out, &name, value, any_url)?;
    }
    Ok(out)
}

/// The `FATAL` of a call that the request's memory limit stopped.
fn over(member: &str) -> Fault {
    Fault::fatal(format!(
        "{member}: the attributes do not fit in the request's memory limit"
    ))
}

/// Adds `more` to `out`, once the request can afford the block it moves into.
fn push(out: &mut String, more: &str) -> Result<(), Fault> {
    if !affords_growth(out.len(), out.capacity(), more.len(), 1) {
        return Err(over(MEMBER));
    }
    out.push_str(more);
    Ok(())
}

/// Adds `value` to `values`, as [`push`] adds to a text.
fn push_value(values: &mut Vec<Value>, value: Value, member: &str) -> Result<(), Fault> {
    if !affords_growth(values.len(), values.capacity(), 1, size_of::<Value>()) {
        return Err(over(member));
    }
    values.push(value);
    Ok(())
}

/// Writes `name` into `out`, after one space when an attribute is already
/// there, so the answer has no space before its first attribute or after its
/// last and a template writes `<a <?= … ?>>`.
fn name_into(out: &mut String, name: &str) -> Result<(), Fault> {
    if !out.is_empty() {
        push(out, " ")?;
    }
    push(out, name)
}

/// The `LogicError` for an integer key in the map.
fn index_key(index: i64) -> Fault {
    logic(format!(
        "{MEMBER}: the key {index} is not an attribute name. Each key must be a string."
    ))
}

/// Every set of `tail`, the variadic argument, merged into one new map.
///
/// The sets are read in order, and each name keeps the place where it first
/// appears. For `class` and `style` the entries join: a `class` string is cut
/// at each space, a `style` string is one entry, a list adds each entry that
/// is not `null`, and `null` adds nothing. Every other name takes the later
/// set's value, `false` and `null` included. Nothing is checked here: the
/// result goes to [`written`], which checks every name and value once.
///
/// Every value goes straight into the new map, whose writes ask the memory
/// limit. A joined name gets a `null` there first, which keeps its place, and
/// its list once every set is read.
fn merged(ctx: &nvs_runtime::Ctx, tail: Value) -> Result<Value, Fault> {
    let Some(pointer) = tail.array_ptr() else {
        return Err(logic(format!("{MERGE}: the sets must be arrays.")));
    };
    let sets = crate::arr::borrowed(pointer);
    let mut out = NvsArray::new();
    // Each way to write `class` and `style`, with the values it has in the
    // sets. Only the letters' case differs, so there are at most 64.
    let mut joins: Vec<(NvsStr, Vec<Value>)> = Vec::new();
    let mut from = 0;
    while let Some(slot) = sets.next_slot(from) {
        from = slot + 1;
        nvs_runtime::poll_deadline(ctx, MERGE)?;
        let set = sets.value_at(slot).unwrap_or_else(Value::null);
        let Some(pointer) = set.array_ptr() else {
            return Err(logic(format!("{MERGE}: each set must be an array.")));
        };
        let set = crate::arr::borrowed(pointer);
        let mut at = 0;
        while let Some(slot) = set.next_slot(at) {
            at = slot + 1;
            let value = set.value_at(slot).unwrap_or_else(Value::null);
            let key = match set.slot_key(slot) {
                Some(SlotKey::Str(key)) => key,
                Some(SlotKey::Index(index)) => {
                    out.set_index(index, borrowed_copy(value));
                    continue;
                }
                None => continue,
            };
            let name = key.as_bytes();
            if !name.eq_ignore_ascii_case(b"class") && !name.eq_ignore_ascii_case(b"style") {
                out.set(key, borrowed_copy(value));
                continue;
            }
            let known = joins.iter().position(|(known, _)| known.as_bytes() == name);
            let place = if let Some(place) = known {
                place
            } else {
                out.set(NvsStr::new(name), Value::null());
                joins.push((key, Vec::new()));
                joins.len() - 1
            };
            push_value(&mut joins[place].1, value, MERGE)?;
        }
    }
    for (key, values) in joins {
        let class = key.as_bytes().eq_ignore_ascii_case(b"class");
        let mut list = NvsArray::new();
        for value in values {
            nvs_runtime::poll_deadline(ctx, MERGE)?;
            join(&mut list, value, class)?;
        }
        if !list.is_empty() {
            out.set(key, Value::array(list));
        }
    }
    Ok(Value::array(out))
}

/// Adds `value`'s entries to `list`, the joined `class` or `style`.
///
/// A write of the list asks the memory limit for the list alone, so the text
/// of each class asks here.
fn join(list: &mut NvsArray, value: Value, class: bool) -> Result<(), Fault> {
    match value.tag() {
        None | Some(Tag::Null) => {}
        Some(Tag::Str) if class => {
            for token in value.as_text().unwrap_or_default().split_ascii_whitespace() {
                if !affords(token.len()) {
                    return Err(over(MERGE));
                }
                list.append(Value::text(token));
            }
        }
        Some(Tag::Str)
            if value
                .as_text()
                .unwrap_or_default()
                .trim_matches(|ch: char| ch.is_ascii_whitespace() || ch == ';')
                .is_empty() => {}
        Some(Tag::Array) => {
            let Some(pointer) = value.array_ptr() else {
                return Ok(());
            };
            let entries = crate::arr::borrowed(pointer);
            let mut from = 0;
            while let Some(slot) = entries.next_slot(from) {
                from = slot + 1;
                let entry = entries.value_at(slot).unwrap_or_else(Value::null);
                if !matches!(entry.tag(), None | Some(Tag::Null)) {
                    list.append(borrowed_copy(entry));
                }
            }
        }
        _ => list.append(borrowed_copy(value)),
    }
    Ok(())
}

/// A value borrowed from an argument, with a reference of its own so that the
/// merged map can hold it.
fn borrowed_copy(value: Value) -> Value {
    #[expect(
        unsafe_code,
        reason = "the value belongs to an argument that outlives this call, so \
                  the copy the merged map stores needs a reference of its own"
    )]
    let value = unsafe { nvs_runtime::OwnedValue::retained(value) };
    value.into_raw()
}

/// One attribute, written into `out`, or nothing when its value leaves it out.
fn attribute(
    ctx: &nvs_runtime::Ctx,
    out: &mut String,
    name: &str,
    value: Value,
    any_url: bool,
) -> Result<(), Fault> {
    checked_name(name)?;
    let is = |known: &str| name.eq_ignore_ascii_case(known);
    let (text, listed) = match value.tag() {
        None | Some(Tag::Null) => return Ok(()),
        Some(Tag::Bool) => {
            let set = value.as_bool() == Some(true);
            if starts_with(name, "aria-") || one_of(WORDED, name) {
                (Cow::Borrowed(if set { "true" } else { "false" }), false)
            } else {
                if set {
                    name_into(out, name)?;
                }
                return Ok(());
            }
        }
        Some(Tag::Array) => {
            let entries = entries(value, name)?;
            if entries.is_empty() {
                return Ok(());
            }
            if is("style") {
                (Cow::Owned(style_list(ctx, &entries, name)?), true)
            } else {
                if is("class") {
                    for entry in &entries {
                        nvs_runtime::poll_deadline(ctx, MEMBER)?;
                        let entry = scalar(entry, name)?.unwrap_or_default();
                        checked_class(&entry, "a `class` entry", false)?;
                    }
                }
                (Cow::Owned(spaced_once(ctx, &entries, name)?), true)
            }
        }
        _ => match scalar(&value, name)? {
            Some(text) => (text, false),
            None => return Ok(()),
        },
    };
    if is("class") && !listed {
        let mut tokens = text.split_ascii_whitespace().peekable();
        if tokens.peek().is_none() {
            return Ok(());
        }
        for token in tokens {
            checked_class(token, "the `class` value", true)?;
        }
    } else if is("id") {
        checked_id(&text, name)?;
    } else if is("style") && !listed && declarations(&text, "the `style` value")? == 0 {
        return Ok(());
    }
    if !any_url && one_of(URL, name) && !url_kept(&text, name) {
        return Ok(());
    }
    name_into(out, name)?;
    push(out, "=\"")?;
    // The escape has no way to stop, so the pieces after a refused one are
    // not written.
    let mut pushed = Ok(());
    nvs_render::html::escape_into(&text, &mut |piece| {
        if pushed.is_ok() {
            pushed = push(out, piece);
        }
    });
    pushed?;
    push(out, "\"")
}

/// Whether `name` is one of `known`, in any case. Nothing is copied, because a
/// name may be as long as the program makes it.
fn one_of(known: &[&str], name: &str) -> bool {
    known.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// Whether `name` starts with `start`, in any case. Nothing is copied.
fn starts_with(name: &str, start: &str) -> bool {
    name.as_bytes()
        .get(..start.len())
        .is_some_and(|first| first.eq_ignore_ascii_case(start.as_bytes()))
}

/// The entries of a list, joined with one space, each different text once.
fn spaced_once(ctx: &nvs_runtime::Ctx, entries: &[Value], name: &str) -> Result<String, Fault> {
    let mut out = String::new();
    let mut seen: HashSet<Cow<'_, str>> = HashSet::new();
    for entry in entries {
        nvs_runtime::poll_deadline(ctx, MEMBER)?;
        let text = scalar(entry, name)?.unwrap_or_default();
        if seen.contains(&text) {
            continue;
        }
        if !seen.is_empty() {
            push(&mut out, " ")?;
        }
        push(&mut out, &text)?;
        // A full set moves into one with twice its buckets, of which it fills
        // seven of eight. Each bucket has one byte more than its entry.
        if seen.len() == seen.capacity() {
            let buckets = (seen.capacity().saturating_mul(16) / 7).max(4);
            if !affords(buckets.saturating_mul(size_of::<Cow<'_, str>>() + 1)) {
                return Err(over(MEMBER));
            }
        }
        seen.insert(text);
    }
    Ok(out)
}

/// Whether the URL attribute `name` keeps `text`: each URL in it names no
/// scheme or one on [`super::SCHEMES`].
///
/// A `ping` or `srcset` is cut at every space and comma and each piece is
/// read. A width or density such as `2x` names no scheme, and a URL a comma
/// cuts in two is read as two, which keeps nothing a browser would run.
fn url_kept(text: &str, name: &str) -> bool {
    if one_of(URL_LISTS, name) {
        return text
            .split(|ch: char| ch.is_ascii_whitespace() || ch == ',')
            .all(scheme_allowed);
    }
    scheme_allowed(text)
}

/// The text of a value that is not a list, or `None` for `null`. The text of
/// a string is not copied.
fn scalar<'a>(value: &'a Value, name: &str) -> Result<Option<Cow<'a, str>>, Fault> {
    let text = match value.tag() {
        None | Some(Tag::Null) => return Ok(None),
        Some(Tag::Str) => return Ok(Some(Cow::Borrowed(value.as_text().unwrap_or_default()))),
        Some(Tag::Int) => value.as_int().unwrap_or_default().to_string(),
        Some(Tag::Uint) => value.as_uint().unwrap_or_default().to_string(),
        Some(Tag::Float) => nvs_runtime::php_float_to_string(value.as_float().unwrap_or_default()),
        Some(Tag::Decimal) => value
            .as_decimal()
            .map(|decimal| decimal.to_string())
            .unwrap_or_default(),
        Some(Tag::Object) if value.class_name().as_deref() == Some(MARKUP_NAME) => {
            return Err(logic(format!(
                "{MEMBER}: the value of `{name}` is a `Core\\Html\\Markup`, which is not \
                 accepted. Its text can end the attribute. Pass the text as a string.",
                name = nvs_runtime::quoted(name)
            )));
        }
        _ => {
            return Err(logic(format!(
                "{MEMBER}: the value of `{name}` must be a string, a number, a bool, null or a \
                 list of strings.",
                name = nvs_runtime::quoted(name)
            )));
        }
    };
    Ok(Some(Cow::Owned(text)))
}

/// The entries of a list value, in order, with each `null` left out. Every one
/// has a text that [`scalar`] gives, and is borrowed from the list.
fn entries(list: Value, name: &str) -> Result<Vec<Value>, Fault> {
    let Some(pointer) = list.array_ptr() else {
        return Ok(Vec::new());
    };
    let array = crate::arr::borrowed(pointer);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(slot) = array.next_slot(from) {
        from = slot + 1;
        let entry = array.value_at(slot).unwrap_or_else(Value::null);
        if matches!(entry.tag(), Some(Tag::Bool | Tag::Array)) {
            return Err(logic(format!(
                "{MEMBER}: a list entry of `{name}` must be a string or null.",
                name = nvs_runtime::quoted(name)
            )));
        }
        if scalar(&entry, name)?.is_some() {
            push_value(&mut out, entry, MEMBER)?;
        }
    }
    Ok(out)
}

/// Checks an attribute name: HTML's grammar, then the two names that are
/// never written.
fn checked_name(name: &str) -> Result<(), Fault> {
    if name.is_empty() {
        return Err(logic(format!("{MEMBER}: an attribute name is empty.")));
    }
    let wrong = |ch: char| {
        ch.is_ascii_whitespace()
            || ch.is_control()
            || matches!(ch, '"' | '\'' | '<' | '>' | '/' | '=' | '`')
    };
    if let Some((at, ch)) = first_wrong(name, wrong) {
        return Err(logic(format!(
            "{MEMBER}: an attribute name contains {} at character {at}. A name cannot contain \
             whitespace, a control character, or any of \" ' < > / = `.",
            shown(ch)
        )));
    }
    if starts_with(name, "on") {
        return Err(logic(format!(
            "{MEMBER}: the attribute `{name}` is not allowed. Its value runs as JavaScript, and \
             escaping does not make it safe.",
            name = nvs_runtime::quoted(name)
        )));
    }
    if name.eq_ignore_ascii_case("srcdoc") {
        return Err(logic(format!(
            "{MEMBER}: the attribute `{name}` is not allowed. Its value is a whole HTML \
             document, and escaping does not make it safe.",
            name = nvs_runtime::quoted(name)
        )));
    }
    Ok(())
}

/// Checks one class. A token of a `class` string has no whitespace already,
/// so `token` says which message names a space.
fn checked_class(class: &str, what: &str, token: bool) -> Result<(), Fault> {
    if class.is_empty() {
        return Err(Fault::thrown(format!("{MEMBER}: {what} is empty.")));
    }
    if let Some((at, ch)) = first_wrong(class, |ch| ch.is_ascii_whitespace() || ch.is_control()) {
        let rest = if token {
            "A class cannot contain a control character."
        } else {
            "One entry is one class, and a class cannot contain whitespace or a control character."
        };
        return Err(Fault::thrown(format!(
            "{MEMBER}: {what} contains {} at character {at}. {rest}",
            shown(ch)
        )));
    }
    Ok(())
}

/// Checks an `id` value.
fn checked_id(id: &str, name: &str) -> Result<(), Fault> {
    if id.is_empty() {
        return Err(Fault::thrown(format!(
            "{MEMBER}: the `{name}` value is empty."
        )));
    }
    if let Some((at, ch)) = first_wrong(id, |ch| ch.is_ascii_whitespace() || ch.is_control()) {
        return Err(Fault::thrown(format!(
            "{MEMBER}: the `{name}` value contains {} at character {at}. An `id` cannot contain \
             whitespace or a control character.",
            shown(ch)
        )));
    }
    Ok(())
}

/// A `style` list's text: each entry is checked, its trailing `;` removed, and
/// the entries joined with `; `.
fn style_list(ctx: &nvs_runtime::Ctx, entries: &[Value], name: &str) -> Result<String, Fault> {
    let mut out = String::new();
    for entry in entries {
        nvs_runtime::poll_deadline(ctx, MEMBER)?;
        let text = scalar(entry, name)?.unwrap_or_default();
        let part = style_entry(&text)?;
        // No entry is empty, so only the first one finds an empty text.
        if !out.is_empty() {
            push(&mut out, "; ")?;
        }
        push(&mut out, part)?;
    }
    Ok(out)
}

/// One `style` list entry, checked, with its trailing `;` removed.
fn style_entry(entry: &str) -> Result<&str, Fault> {
    let trimmed = entry.trim();
    let trimmed = trimmed.strip_suffix(';').unwrap_or(trimmed).trim_end();
    if declarations(trimmed, "a `style` entry")? == 0 {
        return Err(Fault::thrown(format!(
            "{MEMBER}: a `style` entry is empty."
        )));
    }
    Ok(trimmed)
}

/// Checks every declaration in `text`, split on `;` outside quotes and
/// parentheses, and counts them. An empty part, such as the one after a
/// trailing `;`, is not a declaration.
fn declarations(text: &str, what: &str) -> Result<usize, Fault> {
    let mut count = 0;
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth = 0usize;
    for (byte, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, ch) {
            (_, '\\') => escaped = true,
            (Some(open), _) if ch == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '{' | '}') => {
                return Err(Fault::thrown(format!(
                    "{MEMBER}: {what} contains {} at character {}. A declaration cannot \
                     contain a brace outside quotes.",
                    shown(ch),
                    position(text, byte)
                )));
            }
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                count += declaration(text, start, byte, what)?;
                start = byte + 1;
            }
            (None, _) => {}
        }
    }
    if quote.is_some() {
        return Err(Fault::thrown(format!(
            "{MEMBER}: {what} has a quote that is not closed."
        )));
    }
    Ok(count + declaration(text, start, text.len(), what)?)
}

/// Checks the declaration in `text[start..end]`, and counts it: `1`, or `0`
/// for a part with nothing in it.
fn declaration(text: &str, start: usize, end: usize, what: &str) -> Result<usize, Fault> {
    let part = &text[start..end];
    if part.trim().is_empty() {
        return Ok(0);
    }
    // Only an error counts a position, because the count starts at the front of `text`. One count
    // per declaration would cost the square of their number.
    let offset = start + (part.len() - part.trim_start().len());
    let at = || position(text, offset);
    let Some(colon) = part.find(':') else {
        return Err(Fault::thrown(format!(
            "{MEMBER}: the declaration at character {} of {what} has no `:`. A declaration is \
             written `property: value`.",
            at()
        )));
    };
    let property = part[..colon].trim();
    if property.is_empty() {
        return Err(Fault::thrown(format!(
            "{MEMBER}: the declaration at character {} of {what} has no property name.",
            at()
        )));
    }
    if part[colon + 1..].trim().is_empty() {
        return Err(Fault::thrown(format!(
            "{MEMBER}: the declaration at character {} of {what} has no value.",
            at()
        )));
    }
    if let Some(wrong) = property_wrong(property) {
        let described = property[wrong..]
            .chars()
            .next()
            .map_or_else(|| "nothing".to_owned(), shown);
        return Err(Fault::thrown(format!(
            "{MEMBER}: the property name at character {} of {what} has {described} at \
             character {}. A property name is a CSS name, such as `color` or `--gap`.",
            at(),
            position(text, offset + wrong)
        )));
    }
    Ok(1)
}

/// The byte offset of the first character that makes `name` not a CSS
/// property name, or `None` when it is one: an identifier, such as `color` or
/// `-webkit-box`, or a custom property, such as `--gap`.
fn property_wrong(name: &str) -> Option<usize> {
    let start = |ch: char| ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii();
    let rest = |ch: char| start(ch) || ch.is_ascii_digit() || ch == '-';
    let (body, offset) = if let Some(custom) = name.strip_prefix("--") {
        if custom.is_empty() {
            return Some(name.len());
        }
        (custom, 2)
    } else {
        let body = name.strip_prefix('-').unwrap_or(name);
        let offset = name.len() - body.len();
        match body.chars().next() {
            Some(first) if start(first) => {}
            _ => return Some(offset),
        }
        (body, offset)
    };
    body.char_indices()
        .find(|(_, ch)| !rest(*ch))
        .map(|(at, _)| offset + at)
}

/// The first character of `text` that `wrong` is true for, with its position
/// counted from 1.
fn first_wrong(text: &str, wrong: impl Fn(char) -> bool) -> Option<(usize, char)> {
    text.chars()
        .enumerate()
        .find(|(_, ch)| wrong(*ch))
        .map(|(at, ch)| (at + 1, ch))
}

/// The position, counted in characters from 1, of the byte offset `byte`.
fn position(text: &str, byte: usize) -> usize {
    #[cfg(test)]
    POSITIONS_COUNTED.with(|counted| counted.set(counted.get() + 1));
    text[..byte].chars().count() + 1
}

#[cfg(test)]
thread_local! {
    /// How many positions [`position`] counted on this thread.
    static POSITIONS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `ch` as a message names it: a word for the whitespace a reader cannot see,
/// a code point for any other control character, and the character in
/// backticks otherwise.
fn shown(ch: char) -> String {
    match ch {
        ' ' => "a space".to_owned(),
        '\t' => "a tab".to_owned(),
        '\n' => "a line break".to_owned(),
        '\r' => "a carriage return".to_owned(),
        '`' => "a backtick".to_owned(),
        ch if ch.is_control() || ch.is_whitespace() => format!("U+{:04X}", u32::from(ch)),
        ch => format!("`{ch}`"),
    }
}

/// A `LogicError` with `message`.
fn logic(message: String) -> Fault {
    Fault::thrown_as(ThrownClass::Logic, message)
}

#[cfg(test)]
mod tests {
    use nvs_runtime::OwnedValue;

    use super::*;
    use crate::tests::limit::most_past_the_limit;

    /// A list may name one long text many times, so its size says nothing about the work. Each
    /// attribute, each set and each entry of a list reads the deadline.
    // covers: Core\Html::attributes, Core\Html::mergeAttributes
    #[test]
    fn a_list_of_attributes_stops_at_an_expired_deadline() {
        let mut list = NvsArray::new();
        list.append(Value::text("color: red"));
        let mut map = NvsArray::new();
        map.set(NvsStr::new(b"style"), Value::array(list));
        let map = OwnedValue::from(map);
        let mut sets = NvsArray::new();
        sets.append(map.clone().into_raw());
        let sets = OwnedValue::from(sets);
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.expire_deadline();
        let written = nvs_runtime::call(
            nvs_core_html_attributes::HELPER,
            &mut ctx,
            &[map.get(), Value::null()],
        );
        let merged = nvs_runtime::call(
            nvs_core_html_merge_attributes::HELPER,
            &mut ctx,
            &[sets.get()],
        );
        assert_eq!(
            [written.map(drop), merged.map(drop)],
            [Err(nvs_runtime::FATAL); 2]
        );
    }

    /// A value the test builds, which [`run`] frees after the call.
    enum V {
        S(&'static str),
        I(i64),
        F(f64),
        B(bool),
        N,
        L(&'static [Option<&'static str>]),
    }

    fn value(v: &V) -> Value {
        match v {
            V::S(text) => Value::text(text),
            V::I(n) => Value::int(*n),
            V::F(n) => Value::float(*n),
            V::B(b) => Value::bool(*b),
            V::N => Value::null(),
            V::L(entries) => {
                let mut list = NvsArray::new();
                for entry in *entries {
                    list.append(entry.map_or_else(Value::null, Value::text));
                }
                Value::array(list)
            }
        }
    }

    /// `written` over a map of `entries`, with the map freed afterwards.
    fn run(entries: &[(&str, V)], any_url: bool) -> Result<String, Fault> {
        let mut map = NvsArray::new();
        for (name, v) in entries {
            map.set(NvsStr::new(name.as_bytes()), value(v));
        }
        let map = OwnedValue::from(map);
        written(&nvs_runtime::Ctx::buffered(), map.get(), any_url)
    }

    fn ok(entries: &[(&str, V)]) -> String {
        run(entries, false).expect("these attributes are valid")
    }

    /// The thrown class and message of a call that throws.
    fn thrown(entries: &[(&str, V)]) -> (ThrownClass, String) {
        match run(entries, false) {
            Err(Fault::Thrown(class, message)) => (class, message.to_string()),
            other => panic!("expected a throw, got {other:?}"),
        }
    }

    /// The checker's view of a literal entry gives the message the run throws,
    /// and nothing for a valid entry or a value it cannot read.
    #[test]
    fn a_literal_entry_gives_the_message_the_run_throws() {
        let fault = |key: &LiteralKey<'_>, value: &LiteralValue<'_>| literal_fault(key, value);
        for (name, v, value) in [
            ("on click", V::S("x"), LiteralValue::Text("x")),
            ("onclick", V::S("x"), LiteralValue::Text("x")),
            ("class", V::S("a\u{7}"), LiteralValue::Text("a\u{7}")),
            ("id", V::S(""), LiteralValue::Text("")),
            ("style", V::S("color red"), LiteralValue::Text("color red")),
            (
                "class",
                V::L(&[Some("two words")]),
                LiteralValue::List(vec![Some("two words")]),
            ),
            (
                "style",
                V::L(&[Some("{")]),
                LiteralValue::List(vec![None, Some("{")]),
            ),
        ] {
            let (_, message) = thrown(&[(name, v)]);
            assert_eq!(
                fault(&LiteralKey::Name(name), &value),
                Some(message),
                "{name}"
            );
        }
        assert_eq!(
            fault(&LiteralKey::Name("class"), &LiteralValue::Text("a b")),
            None
        );
        assert_eq!(fault(&LiteralKey::Name("id"), &LiteralValue::Other), None);
        assert_eq!(
            fault(&LiteralKey::Name("title"), &LiteralValue::Text("")),
            None
        );
        let Fault::Thrown(_, index) = index_key(0) else {
            panic!("an integer key throws");
        };
        assert_eq!(
            fault(&LiteralKey::Index(0), &LiteralValue::Other),
            Some(index.to_string())
        );
    }

    // covers: Core\Html::attributes
    #[test]
    fn each_kind_of_value_is_written_escaped_and_double_quoted() {
        assert_eq!(
            ok(&[
                ("title", V::S("a \"b\" & <c>")),
                ("tabindex", V::I(3)),
                ("data-ratio", V::F(1.5)),
                ("hidden", V::B(true)),
                ("disabled", V::B(false)),
                ("value", V::N),
            ]),
            "title=\"a &quot;b&quot; &amp; &lt;c&gt;\" tabindex=\"3\" data-ratio=\"1.5\" hidden"
        );
        assert_eq!(ok(&[]), "");
    }

    #[test]
    fn aria_and_the_three_worded_attributes_write_true_and_false() {
        assert_eq!(
            ok(&[
                ("aria-hidden", V::B(true)),
                ("ARIA-expanded", V::B(false)),
                ("contenteditable", V::B(true)),
                ("draggable", V::B(false)),
                ("spellcheck", V::B(false)),
                ("aria-label", V::N),
            ]),
            "aria-hidden=\"true\" ARIA-expanded=\"false\" contenteditable=\"true\" \
             draggable=\"false\" spellcheck=\"false\""
        );
    }

    #[test]
    fn a_list_is_joined_with_spaces_once_per_entry_and_an_empty_one_is_left_out() {
        assert_eq!(
            ok(&[
                (
                    "class",
                    V::L(&[Some("btn"), None, Some("md:flex"), Some("btn")])
                ),
                ("rel", V::L(&[Some("noopener"), Some("noreferrer")])),
                ("aria-describedby", V::L(&[None, None])),
                ("data-x", V::L(&[])),
            ]),
            "class=\"btn md:flex\" rel=\"noopener noreferrer\""
        );
        assert_eq!(ok(&[("class", V::S("  "))]), "");
        assert_eq!(
            ok(&[("class", V::S("w-1/2 2xl:p-4"))]),
            "class=\"w-1/2 2xl:p-4\""
        );
    }

    #[test]
    fn style_is_a_string_or_a_list_of_declarations() {
        assert_eq!(
            ok(&[("style", V::S("color: red; background: url(\"a;b.png\");"))]),
            "style=\"color: red; background: url(&quot;a;b.png&quot;);\""
        );
        assert_eq!(
            ok(&[(
                "style",
                V::L(&[
                    Some("color: red;"),
                    None,
                    Some("--gap: 4px"),
                    Some("-webkit-box-flex: 1")
                ]),
            )]),
            "style=\"color: red; --gap: 4px; -webkit-box-flex: 1\""
        );
        assert_eq!(ok(&[("style", V::S(" ; "))]), "");
    }

    #[test]
    fn a_style_counts_a_position_only_for_an_error() {
        let before = POSITIONS_COUNTED.get();
        let style = " a: b;".repeat(1_000);
        assert_eq!(declarations(&style, "the value").ok(), Some(1_000));
        assert_eq!(POSITIONS_COUNTED.get(), before);
        assert!(declarations(&format!("{style}c"), "the value").is_err());
        assert_eq!(POSITIONS_COUNTED.get(), before + 1);
    }

    #[test]
    fn a_url_with_an_unsafe_scheme_leaves_its_attribute_out() {
        for unsafe_url in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "java\tscript:alert(1)",
            " \njavascript:alert(1)",
            "data:text/html,<b>x</b>",
            "vbscript:x",
        ] {
            for name in URL {
                assert_eq!(
                    ok(&[(name, V::S(unsafe_url))]),
                    "",
                    "{name} = {unsafe_url:?}"
                );
            }
            assert_eq!(ok(&[("HREF", V::S(unsafe_url))]), "", "{unsafe_url:?}");
        }
        for kept in [
            "https://example.com/a?b=1&c=2",
            "http://example.com",
            "mailto:a@example.com",
            "tel:+15550100",
            "//example.com/x",
            "/path:with-colon",
            "?q=a:b",
            "#top",
            "page.html",
        ] {
            let written = ok(&[("href", V::S(kept))]);
            assert!(written.starts_with("href=\""), "{kept:?} gave {written:?}");
        }
    }

    #[test]
    fn one_unsafe_url_in_a_srcset_or_ping_leaves_the_whole_attribute_out() {
        assert_eq!(
            ok(&[("srcset", V::S("a.png 1x, javascript:alert(1) 2x"))]),
            ""
        );
        assert_eq!(ok(&[("ping", V::S("/a javascript:x"))]), "");
        assert_eq!(
            ok(&[("srcset", V::S("a.png 1x, https://example.com/b.png 2x"))]),
            "srcset=\"a.png 1x, https://example.com/b.png 2x\""
        );
    }

    #[test]
    fn allow_any_url_writes_every_url_still_escaped() {
        assert_eq!(
            run(&[("href", V::S("javascript:go(\"x\")"))], true).expect("valid"),
            "href=\"javascript:go(&quot;x&quot;)\""
        );
        assert_eq!(
            run(&[("src", V::S("data:image/png;base64,AA=="))], true).expect("valid"),
            "src=\"data:image/png;base64,AA==\""
        );
    }

    #[test]
    fn a_framework_attribute_name_is_written_like_any_other() {
        assert_eq!(
            ok(&[
                ("x-data", V::S("{ open: false }")),
                ("@click", V::S("open = true")),
                (":class", V::S("{ on: open }")),
                ("hx-get", V::S("/rows")),
            ]),
            "x-data=\"{ open: false }\" @click=\"open = true\" :class=\"{ on: open }\" \
             hx-get=\"/rows\""
        );
    }

    #[test]
    fn an_invalid_name_throws_a_logic_error_that_names_the_character() {
        for (name, says) in [
            ("", "an attribute name is empty."),
            ("a b", "contains a space at character 2."),
            ("a\"b", "contains `\"` at character 2."),
            ("x>", "contains `>` at character 2."),
            ("a/b", "contains `/` at character 2."),
            ("a=b", "contains `=` at character 2."),
            ("a`b", "contains a backtick at character 2."),
            ("a\u{7}", "contains U+0007 at character 2."),
            ("onclick", "the attribute `onclick` is not allowed."),
            ("OnLoad", "the attribute `OnLoad` is not allowed."),
            ("srcDoc", "the attribute `srcDoc` is not allowed."),
        ] {
            let (class, message) = thrown(&[(name, V::S("x"))]);
            assert!(matches!(class, ThrownClass::Logic), "{name:?}");
            assert!(message.contains(says), "{name:?}: {message}");
            assert!(message.starts_with(MEMBER), "{message}");
        }
    }

    #[test]
    fn an_invalid_class_id_or_style_throws_a_runtime_error_without_the_value() {
        for (entries, says) in [
            (
                vec![("class", V::L(&[Some("a b")]))],
                "a `class` entry contains a space at character 2.",
            ),
            (
                vec![("class", V::L(&[Some("")]))],
                "a `class` entry is empty.",
            ),
            (
                vec![("class", V::S("a\u{1}b"))],
                "the `class` value contains U+0001 at character 2.",
            ),
            (vec![("id", V::S(""))], "the `id` value is empty."),
            (
                vec![("id", V::S("main menu"))],
                "the `id` value contains a space at character 5.",
            ),
            (
                vec![("style", V::S("color red"))],
                "the declaration at character 1 of the `style` value has no `:`.",
            ),
            (
                vec![("style", V::S("color: red; : blue"))],
                "the declaration at character 13 of the `style` value has no property name.",
            ),
            (
                vec![("style", V::S("color:"))],
                "the declaration at character 1 of the `style` value has no value.",
            ),
            (
                vec![("style", V::S("color: red} body {x: y"))],
                "the `style` value contains `}` at character 11.",
            ),
            (
                vec![("style", V::S("co lor: red"))],
                "has a space at character 3.",
            ),
            (vec![("style", V::S("1x: red"))], "has `1` at character 1."),
            (
                vec![("style", V::S("content: \"x"))],
                "the `style` value has a quote that is not closed.",
            ),
            (
                vec![("style", V::L(&[Some("color: red"), Some(" ; ")]))],
                "a `style` entry is empty.",
            ),
        ] {
            let (class, message) = thrown(&entries);
            assert!(matches!(class, ThrownClass::Runtime), "{message}");
            assert!(message.contains(says), "{message}\n  wanted {says}");
        }
    }

    #[test]
    fn a_style_brace_or_semicolon_inside_quotes_or_parentheses_is_text() {
        assert_eq!(
            ok(&[("style", V::S("content: \"{;}\"; background: url(a;b)"))]),
            "style=\"content: &quot;{;}&quot;; background: url(a;b)\""
        );
    }

    #[test]
    fn a_list_key_or_a_bool_list_entry_throws_a_logic_error() {
        let mut list = NvsArray::new();
        list.append(Value::text("disabled"));
        let list = OwnedValue::from(list);
        let mut entry = NvsArray::new();
        entry.append(Value::bool(true));
        let mut map = NvsArray::new();
        map.set(NvsStr::new(b"class"), Value::array(entry));
        let map = OwnedValue::from(map);
        for (argument, says) in [
            (list.get(), "the key 0 is not an attribute name."),
            (
                map.get(),
                "a list entry of `class` must be a string or null.",
            ),
        ] {
            match written(&nvs_runtime::Ctx::buffered(), argument, false) {
                Err(Fault::Thrown(ThrownClass::Logic, message)) => {
                    assert!(message.contains(says), "{message}");
                }
                other => panic!("expected a LogicError, got {other:?}"),
            }
        }
    }

    /// `merged` over `sets`, as its keys in order and the result `written`.
    fn merge(sets: &[&[(&str, V)]]) -> (Vec<String>, String) {
        let mut tail = NvsArray::new();
        for set in sets {
            let mut map = NvsArray::new();
            for (name, v) in *set {
                map.set(NvsStr::new(name.as_bytes()), value(v));
            }
            tail.append(Value::array(map));
        }
        let tail = Value::array(tail);
        let result =
            merged(&nvs_runtime::Ctx::buffered(), tail).expect("a merge of arrays succeeds");
        let pointer = result.array_ptr().expect("a merge answers an array");
        let array = crate::arr::borrowed(pointer);
        let mut keys = Vec::new();
        let mut from = 0;
        while let Some(slot) = array.next_slot(from) {
            from = slot + 1;
            if let Some(SlotKey::Str(key)) = array.slot_key(slot) {
                keys.push(String::from_utf8_lossy(key.as_bytes()).into_owned());
            }
        }
        let text = written(&nvs_runtime::Ctx::buffered(), result, false)
            .expect("the merged attributes are valid");
        #[expect(
            unsafe_code,
            reason = "this test owns the one reference to the sets and to the result"
        )]
        unsafe {
            drop(OwnedValue::from_raw(tail));
            drop(OwnedValue::from_raw(result));
        }
        (keys, text)
    }

    // covers: Core\Html::mergeAttributes
    #[test]
    fn the_later_set_wins_for_a_string_true_false_and_null() {
        let (keys, text) = merge(&[
            &[
                ("type", V::S("button")),
                ("disabled", V::B(true)),
                ("hidden", V::B(false)),
                ("title", V::S("Save")),
            ],
            &[
                ("type", V::S("submit")),
                ("disabled", V::B(false)),
                ("hidden", V::B(true)),
                ("title", V::N),
            ],
        ]);
        assert_eq!(keys, ["type", "disabled", "hidden", "title"]);
        assert_eq!(text, "type=\"submit\" hidden");
    }

    #[test]
    fn class_and_style_join_from_strings_and_lists() {
        let (_, text) = merge(&[
            &[
                ("class", V::S("btn  btn-primary")),
                ("style", V::S("color: red;")),
            ],
            &[
                ("class", V::L(&[Some("wide"), None, Some("btn")])),
                ("style", V::L(&[Some("margin: 0"), None])),
            ],
            &[("class", V::N), ("style", V::S(" ; "))],
            &[("class", V::S("md:flex"))],
        ]);
        assert_eq!(
            text,
            "class=\"btn btn-primary wide md:flex\" style=\"color: red; margin: 0\""
        );
    }

    #[test]
    fn each_name_keeps_the_place_where_it_first_appears() {
        let (keys, _) = merge(&[
            &[("id", V::S("a")), ("class", V::N)],
            &[
                ("href", V::S("/x")),
                ("id", V::S("b")),
                ("class", V::S("c")),
            ],
        ]);
        assert_eq!(keys, ["id", "class", "href"]);
    }

    #[test]
    fn no_sets_give_an_empty_map_and_one_set_gives_its_own_attributes() {
        assert_eq!(merge(&[]), (Vec::new(), String::new()));
        let (keys, text) = merge(&[&[
            ("class", V::S("a b")),
            ("title", V::S("x")),
            ("open", V::B(true)),
        ]]);
        assert_eq!(keys, ["class", "title", "open"]);
        assert_eq!(text, "class=\"a b\" title=\"x\" open");
    }

    /// A map with the one entry `name`.
    fn map_of(name: &str, value: Value) -> OwnedValue {
        let mut map = NvsArray::new();
        map.set(NvsStr::new(name.as_bytes()), value);
        OwnedValue::from(map)
    }

    // covers: Core\Html::attributes, Core\Html::mergeAttributes
    #[test]
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    fn attributes_stop_at_the_memory_limit_while_they_are_written() {
        let mut sets = NvsArray::new();
        sets.append(map_of("class", Value::text(&"ab ".repeat(300_000))).into_raw());
        let sets = OwnedValue::from(sets);
        let merged = most_past_the_limit(nvs_core_html_merge_attributes::HELPER, &[sets.get()]);

        // One text of 64 KiB in 1,000 entries, and a text of quotes, which are
        // each written as six bytes.
        let entry = OwnedValue::text(&format!("--a: {}", "b".repeat(64 << 10)));
        let mut list = NvsArray::new();
        for _ in 0..1_000 {
            list.append(borrowed_copy(entry.get()));
        }
        let list = OwnedValue::from(list);
        let mut past = vec![("merged", merged)];
        for (name, value) in [
            ("style", borrowed_copy(list.get())),
            ("title", Value::text(&"\"".repeat(4 << 20))),
        ] {
            let map = map_of(name, value);
            let args = [map.get(), Value::null()];
            past.push((
                name,
                most_past_the_limit(nvs_core_html_attributes::HELPER, &args),
            ));
        }
        // A merge fills a map. While a map moves to a larger store, the old store
        // is there too and is not asked for, so its bound is wider.
        assert!(
            past.iter().all(|(name, most)| {
                *most
                    < if *name == "merged" {
                        2 << 20
                    } else {
                        256 << 10
                    }
            }),
            "bytes past the limit: {past:?}"
        );
    }

    /// A name is read in any case and copied only into the answer, whatever its
    /// value is.
    // covers: Core\Html::attributes
    #[test]
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    fn a_long_attribute_name_is_copied_only_into_the_answer() {
        let name = "A".repeat(3 << 20);
        let past = [
            ("true", Value::bool(true)),
            ("false", Value::bool(false)),
            ("null", Value::null()),
            ("a text", Value::text("x")),
        ]
        .map(|(kind, value)| {
            let map = map_of(&name, value);
            let args = [map.get(), Value::null()];
            (
                kind,
                most_past_the_limit(nvs_core_html_attributes::HELPER, &args),
            )
        });
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }
}
