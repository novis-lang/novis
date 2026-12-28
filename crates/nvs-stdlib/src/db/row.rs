//! The accessors on what a statement returned — `Core\Db\Rows`,
//! `Core\Db\Row`, `Core\Db\Column` and `Core\Db\Write` — and the
//! hydration `queryAs` does into a declared class.
//!
//! A row is an array the query already built, so every member here reads that
//! and never the wire. The typed accessors are where the type a value is stored
//! as meets the one the caller asked for, which is why [`Requested`] has three
//! answers and not two: `rule:core-classes/db-column-types`
//! names "no such column" and "a value that will not fit" as different
//! refusals, and a `bool` that is really a `0` has to be told from a `7`.
//!
//! [`nvs_core_db_row_instant`] reads a column that carries its own zone, and a
//! zone-less one through the zone the connection declared. A derived
//! `Instant` property reads both the same way, through
//! [`crate::time::instant_of_datetime`].

use super::*;

/// The rows one of [`ROWS`]'s members reads, borrowed from its receiver.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot holding anything but an array: the slot is
/// written by [`nvs_core_db_connection_query`] and
/// [`nvs_core_db_connection_query_as`] out of one [`queried_rows`] and by
/// nothing else, so that is a paste error in this crate rather than anything a
/// program can cause.
pub(super) fn result_rows(
    args: &[Value],
    member: &str,
) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let receiver = crate::instance::receiver(args[0], &ROWS, member)?;
    let held = crate::instance::slot(receiver, ROWS_AT);
    let array = held.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{ROWS_NAME}::{member} found tag {} in its `{ROWS_SLOT}` slot",
            held.tag_byte()
        ))
    })?;
    Ok(crate::arr::borrowed(array))
}

/// The class a [`ROWS`] hydrates its rows into, or `None` where they stay
/// [`ROW`]s — [`ROWS_CLASS_SLOT`], read by the three members that hand a row
/// out and by nothing else.
///
/// # Errors
///
/// [`crate::instance::receiver`]'s, for a receiver of the wrong class. The slot
/// itself cannot refuse: a value that is not a descriptor is the `null`
/// [`nvs_core_db_connection_query`] wrote.
pub(super) fn rows_class(
    args: &[Value],
    member: &str,
) -> Result<Option<*const nvs_runtime::ClassDesc>, Fault> {
    let receiver = crate::instance::receiver(args[0], &ROWS, member)?;
    Ok(crate::instance::slot(receiver, ROWS_CLASS_AT).as_class_desc())
}

/// One row of a [`ROWS`] as the object its member answers with: a [`ROW`] over
/// the very array the receiver holds, or — where [`rows_class`] named one — an
/// instance of the class `queryAs<T>`'s call site wrote.
///
/// **Each row asks the request's ceiling first.** `all`, `iterate` and a
/// `queryAs` build one object per row in a loop that reaches no poll, so a
/// request already past its ceiling, or refused a growth, stops here with the
/// memory `FATAL` before the next object. The check is three thread-local reads
/// per row.
///
/// # Errors
///
/// The memory `FATAL` once the request holds more than its ceiling,
/// [`hydrate`]'s, for the second shape, and a [`Fault::fatal`] for a row slot
/// holding anything but an array, which is [`row_at`]'s paste error.
pub(super) fn row_object(
    ctx: &mut nvs_runtime::Ctx,
    row: Value,
    class: Option<*const nvs_runtime::ClassDesc>,
    member: &str,
) -> Result<Value, Fault> {
    if nvs_runtime::budget::over_ceiling() || nvs_runtime::budget::refused() {
        return Err(ctx.memory_breach().unwrap_or_else(|| {
            Fault::fatal(format!(
                "{ROWS_NAME}::{member}: the rows do not fit in the request's memory limit"
            ))
        }));
    }
    let Some(class) = class else {
        return Ok(crate::instance::build(&ROW, [owned(row)]));
    };
    let held = row.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{ROWS_NAME}::{member} found tag {} where a row should be",
            row.tag_byte()
        ))
    })?;
    let columns = crate::arr::borrowed(held);
    #[expect(
        unsafe_code,
        reason = "the descriptor came out of a `ClassDescConst` the compiled unit \
                  owns, written into this receiver's own slot by \
                  `nvs_core_db_connection_query_as`, so it outlives this call, and \
                  the unit filled its method table before any code ran"
    )]
    unsafe {
        hydrate(ctx, class, &columns)
    }
}

/// One row built into the class `queryAs<T>`'s call site wrote — `rule:core-classes/derive-reports-every-field`'s
/// accumulate-then-construct, over a row whose columns `rule:core-classes/db-column-types`'s type map
/// has already decoded.
///
/// **Every field is a check and not a parse**, which is the whole difference
/// from [`crate::json`]'s walk over the same [`nvs_runtime::CodecField`] list:
/// a column arrives as the Novis value `rule:core-classes/db-column-types` names for its SQL type, so what is
/// left is whether that value is the one the field declares — and `rule:core-classes/db-column-types`'s
/// "losslessly or throws" is what decides the two integer types against each
/// other, exactly as [`ROW`]'s own typed readers do.
///
/// **`rule:core-classes/derive-reports-every-field`'s `path` is the column name**, which that rule says outright for
/// the `Db` half, so a list element's position rides in its message rather
/// than in a dotted path.
///
/// **Two doors, and the class picks which.**
/// `rule:core-classes/derive-generates-what-is-missing` makes the row format
/// one-directional, so `Core\Db\Codec` declares `fromRow` alone and a class
/// that writes it carries no attribute to go with it. Such a class records no
/// mapping, so an empty [`nvs_runtime::ClassDesc::db_codec`] is the *written*
/// member's door rather than a refusal: the row is handed over as the
/// [`ROW`] every other caller would have been given, and whatever the member
/// built is the instance. The mapping below is the other door, and
/// `rule:core-classes/db-column-types` admits them beside each other.
///
/// # Errors
///
/// A `ParseError` carrying every bad column at once in its `issues`. A class
/// that took neither door — no `#[Db\Derive]` and no
/// `fromRow` — is a `LogicError` instead: it is the program's mistake rather
/// than the row's, and `nvs_types::derive`'s `check_row_sites` says it as
/// `E0806` while compiling — what stays here is the backstop for a class built
/// by hand, which no call site named.
///
/// # Safety
///
/// `class` must refer to a live descriptor whose method table `nvs-codegen` has
/// filled.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(super) unsafe fn hydrate(
    ctx: &mut nvs_runtime::Ctx,
    class: *const nvs_runtime::ClassDesc,
    row: &NvsArray,
) -> Result<Value, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let desc = unsafe { &*class };
    let fields = desc.db_codec();
    if fields.is_empty() {
        return hand_written(ctx, desc, row);
    }
    let mut ctor_args = vec![Value::null(); desc.ctor_arity()];
    let mut filled = vec![false; desc.ctor_arity()];
    let mut issues: Vec<(String, String)> = Vec::new();
    for field in fields {
        let outcome = match row.get(field.key.as_bytes()) {
            Some(held) => match zone_less_instant(field, held) {
                Some(instant) => Ok(instant),
                None => hydrated(field, held),
            },
            // A column the result does not carry is this door's absent key, and
            // `rule:core-api/required-optional-and-nullable` answers it here as
            // `crate::json` answers it at the other one: a field whose
            // constructor parameter declares a default is filled from that
            // constant, which rides on the field because a hydration is not the
            // call site that would otherwise emit it.
            None => match &field.default {
                Some(default) => Ok(default.materialize()),
                None => Err(format!(
                    "the result has no column `{}` — a `#[Db\\Field(name: \"…\")]` is how a property \
                     reads one under another name",
                    field.key
                )),
            },
        };
        match outcome {
            Ok(value) => match field.param.filter(|at| *at < ctor_args.len()) {
                Some(at) => {
                    ctor_args[at] = value;
                    filled[at] = true;
                }
                None => {
                    release_all(&[value]);
                    release_all(&ctor_args);
                    // Unreachable from source with no diagnostic to name:
                    // `field.param` and `desc.ctor_arity()` are two readings of
                    // one class's own constructor, both written while compiling
                    // that class.
                    return Err(Fault::fatal(format!(
                        "internal error: `{}`'s `{}` property names constructor parameter {:?} of {}",
                        desc.name(),
                        field.key,
                        field.param,
                        desc.ctor_arity()
                    )));
                }
            },
            Err(why) => issues.push((field.key.clone(), why)),
        }
    }

    if !issues.is_empty() {
        release_all(&ctor_args);
        return Err(crate::issue::parse_errors(
            format!(
                "{QUERY_AS}: {} column(s) of `{}` did not match the row",
                issues.len(),
                desc.name()
            ),
            issues
                .iter()
                .map(|(path, message)| (path.as_str(), message.as_str())),
        ));
    }
    // `rule:core-classes/derive-property-list`'s skipped field, exactly as
    // `Core\Json::decodeAs` meets it: a field the mapping carries is filled from
    // its own default above, and a property `skip: true` removed from the
    // mapping leaves a parameter no field names, so there is no field here to
    // read a constant off. `nvs_types::derive`'s `check_row_sites` refuses a
    // `queryAs<T>` naming such a class while compiling, as `check_json_sites`
    // does at the document door; this stays as the backstop for a class built
    // by hand.
    if let Some(index) = filled.iter().position(|done| !done) {
        release_all(&ctor_args);
        return Err(Fault::fatal(format!(
            "{QUERY_AS}: `{}`'s constructor parameter {index} is not a codec property, which \
             `E0806` refuses at the call that names such a class",
            desc.name()
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the same live descriptor, and one argument per constructor \
                  parameter, which this frame owns and hands over; `hydrated`, \
                  `zone_less_instant` or the compiled default gave each the type \
                  its property declares"
    )]
    unsafe {
        nvs_runtime::construct(ctx, class, &ctor_args)
    }
}

/// The one member `Core\Db\Codec` declares —
/// `static fromRow(Db\Row $row): static`. `nvs_types::derive` owns the spelling
/// as the half a `#[Db\Derive]` generates, and the two never both exist on one
/// class: `E0757` refuses an attribute that would generate what the class
/// already wrote.
const FROM_ROW: &str = "fromRow";

/// [`hydrate`]'s other door: the row handed to the [`FROM_ROW`] the class wrote
/// itself, as the [`ROW`] a `query` would have answered with.
///
/// The object is built here rather than borrowed from a caller because
/// [`hydrate`]'s two callers hold the columns and not a row object — a
/// `queryEach`'s row is one it has just decoded, and a `queryAs`'s is a slot of
/// the result array. It is this frame's own reference for the length of the
/// call: [`nvs_runtime::call_static_on`] retains every argument it passes, so
/// the release below is what frees it and the array it wraps.
///
/// # Errors
///
/// [`ThrownClass::Logic`] where the class declares no [`FROM_ROW`] either,
/// which is the backstop [`hydrate`]'s own docs describe, and
/// [`Fault::Pending`] where the member itself threw.
fn hand_written(
    ctx: &mut nvs_runtime::Ctx,
    desc: &nvs_runtime::ClassDesc,
    row: &NvsArray,
) -> Result<Value, Fault> {
    let written = crate::instance::build(&ROW, [Value::array(row.clone())]);
    #[expect(
        unsafe_code,
        reason = "the caller of `hydrate` owes a live descriptor with its method \
                  table, and the row object is this frame's own reference"
    )]
    let called =
        unsafe { nvs_runtime::call_static_on(ctx, std::ptr::from_ref(desc), FROM_ROW, &[written]) };
    release_all(&[written]);
    if let Some(built) = called? {
        return crate::instance::built_as(built, desc, FROM_ROW);
    }
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{QUERY_AS}: `{}` has no `#[Db\\Derive]` attribute and no `{FROM_ROW}` method, \
             so a row cannot be turned into one. Add the attribute, or write `{FROM_ROW}` \
             yourself. The compiler reports this as `E0806` where it can see the class",
            desc.name()
        ),
    ))
}

/// A fresh, owned `Core\Time\Instant` where `field` is a scalar `Instant`
/// property and the column is zone-less, and `None` otherwise.
///
/// A zone-less column gives a `Core\Time\DateTime` in the zone the connection
/// declared, and the property takes its moment, as `Row::instant` does
/// (`rule:core-classes/db-column-types`). A list's element is not converted.
fn zone_less_instant(field: &nvs_runtime::CodecField, held: Value) -> Option<Value> {
    use nvs_runtime::CodecTy;

    if !matches!(field.ty, CodecTy::Class | CodecTy::ValueText)
        || field.class.as_deref() != Some(crate::time::INSTANT.name)
    {
        return None;
    }
    crate::time::instant_of_datetime(held)
}

/// One column as the value one [`nvs_runtime::CodecField`] takes, with a
/// reference the caller owns — or the message of the issue
/// `rule:core-classes/derive-reports-every-field` records for why it is not
/// that value.
///
/// A list whose elements all have the declared type is the row's own array with
/// one more reference. Where [`converted`] gives an element another tag, such as
/// an `INT` element of an `array<bool>`, the property gets a new array of the
/// converted elements, because the row keeps the column as the driver sent it.
/// That array is the only memory this allocates.
pub(super) fn hydrated(field: &nvs_runtime::CodecField, held: Value) -> Result<Value, String> {
    if held.tag() == Some(Tag::Null) {
        return if field.nullable || matches!(field.ty, nvs_runtime::CodecTy::Mixed) {
            Ok(owned(held))
        } else {
            Err(
                "the column is SQL NULL and the property is not declared `?T`. A NULL column \
                 is read as `null`, so the property needs a nullable type"
                    .to_owned(),
            )
        };
    }
    let nvs_runtime::CodecTy::List = field.ty else {
        return converted(field.ty, field.cases.as_ref(), field.class.as_deref(), held)
            .and_then(|value| admitted(field, value))
            .map(owned);
    };
    let Some(element) = field.element.as_ref() else {
        return Err(
            "this property is a list whose element type the derive pass did not record".to_owned(),
        );
    };
    // A column is one value, so a row's list is flat: `nvs_types::derive`'s
    // row-site check refuses a nested list or an inline shape at the
    // declaration, and this is the backstop for a descriptor built by hand.
    if element.element.is_some() {
        return Err(
            "this property is a list of lists, and no column can be read as one".to_owned(),
        );
    }
    let held_ptr = held
        .array_ptr()
        .ok_or_else(|| wanted("an `array<T>` column", held))?;
    let elements = crate::arr::borrowed(held_ptr);
    // `None` while every element so far is the one the column holds.
    let mut rebuilt: Option<NvsArray> = None;
    let mut from = 0usize;
    while let Some(slot) = elements.next_slot(from) {
        let one = elements
            .value_at(slot)
            .expect("next_slot only names live entries");
        // A NULL element is `null` in an `array<?T>` property, and one issue
        // in an `array<T>` one: PostgreSQL's array types all admit a NULL, so
        // the declared element type is what decides.
        let value = if one.tag() == Some(Tag::Null) {
            if !element.nullable {
                return Err(format!(
                    "element {slot}: the element is SQL NULL and the element type is not \
                     declared `?T`. Declare the property `array<?T>` to read a NULL element \
                     as `null`"
                ));
            }
            one
        } else {
            converted(
                element.ty,
                field.cases.as_ref(),
                field.class.as_deref(),
                one,
            )
            .and_then(|value| admitted(field, value))
            .map_err(|why| format!("element {slot}: {why}"))?
        };
        if rebuilt.is_none() && value.tag() != one.tag() {
            rebuilt = Some(first_elements(&elements, slot));
        }
        if let Some(list) = &mut rebuilt {
            list.append(owned(value));
        }
        from = slot + 1;
    }
    Ok(rebuilt.map_or_else(|| owned(held), Value::array))
}

/// The elements of `list` before `end`, in a new array with a reference to each.
fn first_elements(list: &NvsArray, end: usize) -> NvsArray {
    let mut copy = NvsArray::new();
    let mut from = 0usize;
    while let Some(slot) = list.next_slot(from).filter(|slot| *slot < end) {
        let value = list
            .value_at(slot)
            .expect("next_slot only names live entries");
        copy.append(owned(value));
        from = slot + 1;
    }
    copy
}

/// `value` where `field` carries no set of allowed values or `value` is one of
/// them, and the issue's message otherwise — `rule:types/single-value-types`'s
/// membership test, run after [`converted`] read the base type, as the JSON
/// decoder runs it. A column read into `"draft"|"live"` is checked the same
/// way a document's key is.
///
/// Takes no reference, as [`converted`] takes none, so a miss leaks nothing.
fn admitted(field: &nvs_runtime::CodecField, value: Value) -> Result<Value, String> {
    match field.allowed.as_ref() {
        Some(allowed) if !allowed.admits(value) => Err(allowed.miss(value)),
        _ => Ok(value),
    }
}

/// One value against one wire type: itself where it already is that type, the
/// same number under the other integer tag where `rule:core-classes/db-column-types`'s "losslessly or
/// throws" allows it, and an issue's message otherwise.
///
/// `class` is the rendered name the *declaration* carried, where `ty` is a
/// [`nvs_runtime::CodecTy::Class`]: the field's own class for a scalar field
/// and the element's for a list's element, which is exactly how
/// [`nvs_runtime::CodecField::class`] holds it — so both callers hand over the
/// same field's, and neither has to know which of the two it is.
///
/// Never a heap value it did not receive, so nothing here allocates or takes a
/// reference — see [`hydrated`].
pub(super) fn converted(
    ty: nvs_runtime::CodecTy,
    cases: Option<&nvs_runtime::EnumCases>,
    class: Option<&str>,
    held: Value,
) -> Result<Value, String> {
    use nvs_runtime::CodecTy;

    match ty {
        // `rule:types/declaration`'s `mixed`: whatever the column held, unchecked.
        CodecTy::Mixed => Ok(held),
        // `rule:core-classes/db-column-types`'s three crossings, and a field asks for one in exactly the words
        // a `Db\Row` reader does: the helpers below are the rule's one home, so
        // `queryAs<T>` cannot drift from `->bool()` the way two copies would.
        CodecTy::Bool => match requested_bool(held) {
            Requested::Is(flag) => Ok(Value::bool(flag)),
            Requested::Lossy(holds) => Err(lossy("`bool`", &holds)),
            Requested::Mismatched => Err(wanted("`bool`", held)),
        },
        CodecTy::Int => match requested_int(held) {
            Requested::Is(number) => Ok(Value::int(number)),
            Requested::Lossy(holds) => Err(lossy("`int`", &holds)),
            Requested::Mismatched => Err(wanted("`int`", held)),
        },
        CodecTy::Uint => match requested_uint(held) {
            Requested::Is(number) => Ok(Value::uint(number)),
            Requested::Lossy(holds) => Err(lossy("`uint`", &holds)),
            Requested::Mismatched => Err(wanted("`uint`", held)),
        },
        CodecTy::Float => match held.tag() {
            Some(Tag::Float) => Ok(held),
            _ => Err(wanted("`float`", held)),
        },
        CodecTy::Str => match held.tag() {
            Some(Tag::Str) => Ok(held),
            _ => Err(wanted("`string`", held)),
        },
        // `rule:core-classes/db-column-types` maps `DECIMAL`/`NUMERIC`/`MONEY` to this and nothing else, so a
        // value reaching here already carries every digit the column held —
        // [`column_value`] is where a scale the type cannot hold is refused
        // (`rule:types/decimal`), before any field asks. What is left is the
        // question the arms above ask: is it what the field declared.
        CodecTy::Decimal => match held.tag() {
            Some(Tag::Decimal) => Ok(held),
            _ => Err(wanted("`decimal`", held)),
        },
        // `rule:core-classes/db-column-types`'s binary families. A `bytes` and a `string` point at the same
        // heap shape and are told apart by the tag alone, which is exactly the
        // distinction `rule:core-classes/db-column-types` makes when it hands a `BLOB` back tainted.
        CodecTy::Bytes => match held.tag() {
            Some(Tag::Bytes) => Ok(held),
            _ => Err(wanted("`bytes`", held)),
        },
        // A case is its backing integer under the enum tag
        // (`rule:enums/representation`), so this tests the column's integer
        // against the declared cases and writes the tag a written case carries.
        CodecTy::Enum => {
            let Some(cases) = cases else {
                return Err(
                    "this property is an enum whose cases the derive pass did not record"
                        .to_owned(),
                );
            };
            let backing = held
                .as_int()
                .map(i128::from)
                .or_else(|| held.as_uint().map(i128::from))
                .ok_or_else(|| wanted("an enum's backing integer", held))?;
            if cases.values.binary_search(&backing).is_err() {
                return Err(format!(
                    "the column holds {backing}, which this enum declares no case for"
                ));
            }
            Ok(if cases.unsigned {
                #[expect(
                    clippy::cast_sign_loss,
                    clippy::cast_possible_truncation,
                    reason = "the value is one of the declared cases, which a `uint`-backed \
                              enum's are all `u64`"
                )]
                Value::enum_uint(backing as u64)
            } else {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "the value is one of the declared cases, which an `int`-backed \
                              enum's are all `i64`"
                )]
                Value::enum_int(backing as i64)
            })
        }
        // A row is a flat list of columns and `nvs_types::derive`'s own
        // `db_reachable` maps none of them to a nested class, so this arm is
        // `rule:core-classes/db-column-types`'s own value types and nothing else.
        // The erasure gives each of them [`CodecTy::ValueText`] with its class
        // label, and a hand-built [`CodecTy::Class`] with a label is answered
        // the same way. The instance is built long
        // before hydration reads it — [`column_value`] is where a driver's
        // components become a `Core\Time` or a `Core\Uuid`, and
        // [`sqlite_column_value`] is where the one driver that sends no
        // components does it off the column's declaration instead — so all this
        // arm asks is the question every other one asks: is it what the field
        // declared.
        //
        // By rendered name rather than by descriptor pointer, because the two
        // sides are written at different times: the label is what
        // `nvs_types::derive` read off the declaration, and the descriptor is
        // the one `crate::instance` gave the value the driver's components
        // built. `rule:core-api/tier-placement` keeps the `Core\` prefix for Tier 0, so no program
        // can declare a second class answering to one of these five names.
        CodecTy::Class | CodecTy::ValueText => {
            let Some(declared) = class else {
                return Err(
                    "this property is a class whose name the derive pass did not record".to_owned(),
                );
            };
            let Some(object) = held.obj_ptr() else {
                return Err(wanted(&format!("`{declared}`"), held));
            };
            #[expect(
                unsafe_code,
                reason = "the value argument owns a reference to a live allocation, \
                          so it is live for the length of this call"
            )]
            let found = unsafe { &*nvs_runtime::NvsObj::class_of(object) };
            if found.name() == declared {
                Ok(held)
            } else {
                Err(format!(
                    "the column came back as a `{}` and this property declares `{declared}`",
                    found.name()
                ))
            }
        }
        // An inline shape is not a column type at all
        // (`rule:core-classes/db-column-types`). `nvs_types::derive` erases one
        // to these arms, and its `check_row_sites` refuses the call site as
        // `E0806` while compiling, so both arms are the backstop for a class
        // built by hand and named by no call site.
        CodecTy::Opaque | CodecTy::Shape => Err(
            "this property's declared type is one no column reads back — an inline \
                                shape"
                .to_owned(),
        ),
        // Unreachable: [`hydrated`] takes the list arm before this is called,
        // and a list's element is never itself a list (`CodecTy::List`).
        CodecTy::List => Err("a list of lists is not a column type".to_owned()),
    }
}

/// The message for a column that came back as something else, said with what
/// it actually is — [`wrong_column_type`]'s shape, for the walk that has a
/// field's declared type in hand rather than a reader's name.
pub(super) fn wanted(want: &str, held: Value) -> String {
    format!(
        "the column came back as {} and this property declares {want}",
        held.tag().map_or("an unknown type", Tag::describe)
    )
}

/// [`wanted`]'s other half, and [`column_out_of_range`]'s counterpart on this
/// side: the column is of the family the field declares and holds a value that
/// does not survive the crossing. `holds` is [`Requested::Lossy`]'s fragment, so
/// a field and a reader say the same thing about the same value.
pub(super) fn lossy(want: &str, holds: &str) -> String {
    format!(
        "the column holds {holds}, so reading it as {want} would change the value. A column \
         is converted only when the value stays the same"
    )
}

/// Releases every reference in `values`, which the caller owns:
/// [`nvs_runtime::construct`]'s "an argument is consumed whether or not the
/// constructor ran", owed by every path out of [`hydrate`] that does not reach
/// it, and the row object of [`hand_written`].
pub(super) fn release_all(values: &[Value]) {
    for value in values {
        #[expect(
            unsafe_code,
            reason = "each entry is a value the caller owns one reference to, or \
                      a scalar, and the caller reads none of them again"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(*value) });
    }
}

/// One row of a [`ROWS`], borrowed — see [`result_rows`] for the refusal.
pub(super) fn row_at(
    rows: &NvsArray,
    slot: usize,
    member: &str,
) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let held = rows
        .value_at(slot)
        .expect("next_slot only names live entries");
    let array = held.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{ROWS_NAME}::{member} found tag {} where a row should be",
            held.tag_byte()
        ))
    })?;
    Ok(crate::arr::borrowed(array))
}

/// The columns of the [`ROW`] one of its members was called on, borrowed —
/// [`result_rows`]'s twin, and its refusal is the same paste error.
pub(super) fn row_columns(
    args: &[Value],
    member: &str,
) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let receiver = crate::instance::receiver(args[0], &ROW, member)?;
    let held = crate::instance::slot(receiver, COLUMNS_AT);
    let array = held.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{ROW_NAME}::{member} found tag {} in its `{COLUMNS_SLOT}` slot",
            held.tag_byte()
        ))
    })?;
    Ok(crate::arr::borrowed(array))
}

/// A column-name argument as the bytes an array is keyed by.
///
/// # Errors
///
/// A [`Fault::fatal`], because every row that takes one declares it `string` and
/// a non-text argument is refused at `E0401` first.
pub(super) fn column_name<'a>(
    value: &'a Value,
    class: &str,
    member: &str,
) -> Result<&'a [u8], Fault> {
    value.as_str_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "{class}::{member} expected a `string` column name, got {}",
            value.tag().map_or("an unknown type", Tag::describe)
        ))
    })
}

/// The throw for an unknown column name, with the names that would have
/// worked — the one thing a caller holding a misspelling wants next. It is the
/// memory limit's `FATAL` where the request has no room for the names, because
/// a statement may name many columns with long aliases.
pub(super) fn unknown_column(class: &str, member: &str, name: &[u8], columns: &NvsArray) -> Fault {
    use nvs_runtime::SlotKey;

    let names = || {
        let mut from = 0;
        std::iter::from_fn(move || {
            let slot = columns.next_slot(from)?;
            from = slot + 1;
            columns.slot_key(slot)
        })
    };
    let mut message = format!(
        "{class}::{member}: no column is named `{}` — this row has ",
        nvs_runtime::quoted(&String::from_utf8_lossy(name)),
    );
    let listed = names().fold(0_usize, |sum, key| {
        sum.saturating_add(match key {
            // The most digits an `int` has, and its sign.
            SlotKey::Index(_) => 20 + ", ".len(),
            SlotKey::Str(name) => name.as_bytes().len() + ", ".len(),
        })
    });
    if let Err(refused) = crate::regex::grow(&mut message, listed, member) {
        return refused;
    }
    for (at, key) in names().enumerate() {
        if at > 0 {
            message.push_str(", ");
        }
        match key {
            SlotKey::Index(index) => message.push_str(&index.to_string()),
            SlotKey::Str(name) => message.push_str(&String::from_utf8_lossy(name.as_bytes())),
        }
    }
    if columns.is_empty() {
        message.push_str("none at all");
    }
    Fault::thrown_as(ThrownClass::Logic, message)
}

/// The value at one column *position*, counted from zero over the server's own
/// description, or `None` for a position the row does not reach — the `int` arm
/// of [`nvs_core_db_rows_column`]'s `int|string` key.
pub(super) fn column_at(row: &NvsArray, index: i64) -> Option<Value> {
    let index = usize::try_from(index).ok()?;
    let mut from = 0usize;
    for _ in 0..index {
        from = row.next_slot(from)? + 1;
    }
    row.next_slot(from).and_then(|slot| row.value_at(slot))
}

/// The column one of [`ROW`]'s eleven typed readers was asked for, borrowed and
/// paired with the name it was asked by, or `None` where the column is SQL
/// `NULL` — which is the `?T` every one of them answers.
///
/// # Errors
///
/// The [`unknown_column`] throw, and [`row_columns`]'s and [`column_name`]'s
/// fatals.
pub(super) fn typed_column<'a>(
    args: &'a [Value],
    member: &str,
) -> Result<(&'a [u8], Option<Value>), Fault> {
    let columns = row_columns(args, member)?;
    let name = column_name(&args[1], ROW_NAME, member)?;
    let value = columns
        .get(name)
        .ok_or_else(|| unknown_column(ROW_NAME, member, name, &columns))?;
    Ok((name, (value.tag() != Some(Tag::Null)).then_some(value)))
}

/// A typed reader's refusal for a column it will not convert — `rule:core-classes/db-column-types`'s
/// "lossless conversion or throws", said with what the column actually is.
pub(super) fn wrong_column_type(member: &str, name: &[u8], value: Value, want: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{ROW_NAME}::{member}: the column `{}` came back as {}, and this method returns \
             {want} only. Use `->get()` with `as` to convert it yourself",
            nvs_runtime::quoted(&String::from_utf8_lossy(name)),
            value.tag().map_or("an unknown type", Tag::describe)
        ),
    )
}

/// The other half of that refusal: the column *is* an integer, and the reader
/// asked for is the one of `int`/`uint` it does not fit.
pub(super) fn column_out_of_range(member: &str, name: &[u8], holds: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{ROW_NAME}::{member}: the column `{}` holds {holds}, so reading it as `{member}` \
             would change the value",
            nvs_runtime::quoted(&String::from_utf8_lossy(name))
        ),
    )
}

/// What one of `rule:core-classes/db-column-types`'s *requests*
/// makes of the value a column's natural type already produced.
///
/// Three answers rather than two, because the two refusals are different
/// questions and a caller says so in different words: [`Self::Lossy`] is the
/// right family and a value that does not survive the crossing, while
/// [`Self::Mismatched`] is a family with no crossing to consider at all. A
/// `DECIMAL` asked for `float` is the second and not the first — `rule:types/decimal` keeps
/// those apart by construction, so there is no value of one that is a value of
/// the other.
pub(super) enum Requested<T> {
    /// `rule:core-classes/db-column-types`'s "losslessly".
    Is(T),
    /// The right family, the wrong value, carrying the fragment that says which
    /// — the number, and why it does not cross. Built here so the reader's
    /// sentence and the `#[Db\Derive]` field's quote one wording.
    Lossy(String),
    /// The wrong family.
    Mismatched,
}

/// `rule:core-classes/db-column-types`'s `bool` request: the one crossing in the map that is neither a column's
/// natural type nor a refusal.
///
/// `BOOLEAN` and `BIT(1)` arrive as `Tag::Bool` already. MySQL and MariaDB have
/// neither, and `rule:core-classes/db-column-types` reads their `TINYINT(1)` as `int` because a display width is
/// not a type and nothing on the wire separates a flag column from a small
/// integer — so the *request* is what decides, and `rule:core-classes/db-column-types` says outright that it
/// decides this one. `0` and `1` are the whole of what a flag column holds; a
/// stored `7` throws rather than reading as PHP's `true`, which is the half of
/// this rule that keeps the conversion lossless.
pub(super) fn requested_bool(value: Value) -> Requested<bool> {
    if let Some(flag) = value.as_bool() {
        return Requested::Is(flag);
    }
    let number = match (value.as_int(), value.as_uint()) {
        (Some(signed), _) => i128::from(signed),
        (_, Some(unsigned)) => i128::from(unsigned),
        _ => return Requested::Mismatched,
    };
    match number {
        0 => Requested::Is(false),
        1 => Requested::Is(true),
        _ => Requested::Lossy(format!("{number}, which is neither `0` nor `1`")),
    }
}

/// `rule:core-classes/db-column-types`'s `int` request, which crosses from the other half of `rule:types/arithmetic`'s one
/// integer and stops where `int` does.
pub(super) fn requested_int(value: Value) -> Requested<i64> {
    if let Some(signed) = value.as_int() {
        return Requested::Is(signed);
    }
    let Some(unsigned) = value.as_uint() else {
        return Requested::Mismatched;
    };
    i64::try_from(unsigned).map_or_else(
        |_| Requested::Lossy(format!("{unsigned}, which is past `int`'s ceiling")),
        Requested::Is,
    )
}

/// `rule:core-classes/db-column-types`'s `uint` request — [`requested_int`]'s twin, and what `BIGINT UNSIGNED`
/// needs: PHP overflows that column to a `float` and stops comparing equal to
/// itself.
pub(super) fn requested_uint(value: Value) -> Requested<u64> {
    if let Some(unsigned) = value.as_uint() {
        return Requested::Is(unsigned);
    }
    let Some(signed) = value.as_int() else {
        return Requested::Mismatched;
    };
    u64::try_from(signed).map_or_else(
        |_| Requested::Lossy(format!("{signed}, which is below `uint`'s floor")),
        Requested::Is,
    )
}

nvs_runtime::nvs_helper! {
    /// `$rows->all(): array<Db\Row>` — every row at once, replacing
    /// `PDO::fetchAll` and the fetch-mode argument that chose its shape.
    ///
    /// One object per row and no second array: a [`ROW`]'s slot takes a
    /// reference to the row [`ROWS`] already holds ([`COLUMNS_SLOT`]), so what
    /// this spends over a result already in memory is one small object each.
    fn nvs_core_db_rows_all(ctx, args: [1]) {
        let rows = result_rows(args, "all")?;
        let class = rows_class(args, "all")?;
        let mut all = NvsArray::new();
        let mut from = 0usize;
        while let Some(slot) = rows.next_slot(from) {
            let row = rows
                .value_at(slot)
                .expect("next_slot only names live entries");
            all.append(row_object(ctx, row, class, "all")?);
            from = slot + 1;
        }
        Ok(Value::array(all))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<Row>::iterate(): Iterator<Row>` — a cursor over one [`ROW`]
    /// per row this value is holding.
    ///
    /// Not a registered member: it is reached by name through this class's
    /// method table, so its receiver is **transferred** rather than borrowed,
    /// which is why this helper releases it and [`nvs_core_db_rows_all`] does
    /// not. [`crate::cursor`]'s module docs own both halves of that.
    ///
    /// The objects are built here rather than shared with a previous `all()`,
    /// because there need not have been one — and it costs no more than `all()`
    /// does for the same reason: a [`ROW`]'s slot takes a reference to the row
    /// [`ROWS`] already holds, so a `foreach` over a thousand rows allocates a
    /// thousand small objects and not a second thousand arrays. The snapshot
    /// a mutable collection's `iterate()` has to take ([`crate::cursor`]
    /// § *Decision: the cursor walks a snapshot, not the live collection*) is
    /// free here as well:
    /// [`ROWS`] has no mutating member, so the array was already frozen when
    /// [`nvs_core_db_connection_query`] built it.
    unsafe fn nvs_core_db_rows_iterate(ctx, args: [1]), releases receiver {
        let rows = result_rows(args, nvs_runtime::sequence::ITERATE)?;
        let class = rows_class(args, nvs_runtime::sequence::ITERATE)?;
        let mut all = NvsArray::new();
        let mut from = 0usize;
        while let Some(slot) = rows.next_slot(from) {
            let row = rows
                .value_at(slot)
                .expect("next_slot only names live entries");
            all.append(row_object(ctx, row, class, nvs_runtime::sequence::ITERATE)?);
            from = slot + 1;
        }
        Ok(crate::cursor::over(all))
    }
}

nvs_runtime::nvs_helper! {
    /// `$rows->first(): ?Db\Row` — the first row, or `null` for none.
    ///
    /// `null` rather than a throw, and rather than PHP's `false`: `rule:core-api/shape-rules` R5
    /// makes `?T` the only absence spelling, and a `select` that matched
    /// nothing is an answer rather than a failure. There is no cursor a second
    /// call would move past, either — this is the first row every time, which
    /// is what makes it safe to write in a condition.
    fn nvs_core_db_rows_first(ctx, args: [1]) {
        let rows = result_rows(args, "first")?;
        let Some(slot) = rows.next_slot(0) else {
            return Ok(Value::null());
        };
        let class = rows_class(args, "first")?;
        let row = rows
            .value_at(slot)
            .expect("next_slot only names live entries");
        row_object(ctx, row, class, "first")
    }
}

nvs_runtime::nvs_helper! {
    /// `$rows->value(): mixed` — the first column of the first row, replacing
    /// `PDOStatement::fetchColumn`.
    ///
    /// **An empty result is `null`, which a NULL column is too**, and the two
    /// are not told apart here. The declared type is `mixed`, so there
    /// is no `?T` to put the absence in that the value itself could not
    /// already be; a caller that has to distinguish them asks `count()`, which
    /// is exact. The alternative — throwing on an empty result — would make
    /// the commonest use, a `select count(*)`, the one shape that has to be
    /// wrapped in a `try`.
    fn nvs_core_db_rows_value(_ctx, args: [1]) {
        let rows = result_rows(args, "value")?;
        let Some(slot) = rows.next_slot(0) else {
            return Ok(Value::null());
        };
        let row = row_at(&rows, slot, "value")?;
        Ok(match row.next_slot(0) {
            Some(at) => owned(
                row.value_at(at)
                    .expect("next_slot only names live entries"),
            ),
            None => Value::null(),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$rows->column(int|string $key): array<mixed>` — one column from every
    /// row, replacing `PDO::fetchAll(PDO::FETCH_COLUMN)`.
    ///
    /// The key is checked against each row rather than once, because the check
    /// *is* the lookup: rows all carry the same columns, so the first row
    /// decides and the rest cost a hash lookup each. An empty result therefore
    /// answers an empty array for a key that names nothing — it describes no
    /// columns for the key to be wrong about, and `columns()` is the member
    /// that answers what a statement described.
    fn nvs_core_db_rows_column(_ctx, args: [2]) {
        let rows = result_rows(args, "column")?;
        let mut taken = NvsArray::new();
        let mut from = 0usize;
        while let Some(slot) = rows.next_slot(from) {
            let row = row_at(&rows, slot, "column")?;
            let found = if let Some(index) = args[1].as_int() {
                column_at(&row, index).ok_or_else(|| {
                    Fault::thrown_as(
                        ThrownClass::Logic,
                        format!(
                            "{ROWS_NAME}::column: there is no column at position {index} — this \
                             row has {}, counted from zero",
                            row.count()
                        ),
                    )
                })?
            } else {
                let name = column_name(&args[1], ROWS_NAME, "column")?;
                row.get(name)
                    .ok_or_else(|| unknown_column(ROWS_NAME, "column", name, &row))?
            };
            taken.append(owned(found));
            from = slot + 1;
        }
        Ok(Value::array(taken))
    }
}

nvs_runtime::nvs_helper! {
    /// `$rows->count(): uint` — how many rows there are, replacing
    /// `PDOStatement::rowCount` on a select.
    ///
    /// Exact, and that is `rule:core-classes/db-statement-members`'s buffered default paying for itself: every row
    /// was read before `query` answered, so this is a length rather than the
    /// driver-dependent guess `rowCount` is on a select.
    fn nvs_core_db_rows_count(_ctx, args: [1]) {
        let rows = result_rows(args, "count")?;
        let held = rows.count();
        let count = u64::try_from(held).map_err(|_| {
            Fault::fatal(format!("{ROWS_NAME}::count: {held} rows do not fit a `uint`"))
        })?;
        Ok(Value::uint(count))
    }
}

nvs_runtime::nvs_helper! {
    /// `$rows->columns(): array<Db\Column>` — what the statement described,
    /// replacing `PDOStatement::getColumnMeta` and `mysqli_fetch_fields`.
    ///
    /// A reader over [`ROWS_COLUMNS_SLOT`] and nothing more: the objects were
    /// built when the result was ([`described_columns`]), so this hands that
    /// array on under a second reference exactly as a [`ROW`] takes one of the
    /// row it reads. Two calls answer the same columns rather than two
    /// descriptions of them, and a result set that matched no rows answers the
    /// same thing a matching one would.
    fn nvs_core_db_rows_columns(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &ROWS, "columns")?;
        Ok(owned(crate::instance::slot(receiver, ROWS_COLUMNS_AT)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$column->name(): string` — the label the server described this column
    /// with, replacing `getColumnMeta`'s `name` key.
    fn nvs_core_db_column_name(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &COLUMN, "name")?;
        Ok(owned(crate::instance::slot(receiver, LABEL_AT)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$column->type(): Db\Column::Type` — what the column was declared as, as
    /// the case [`COLUMN_TYPE`] registers rather than the vendor type name
    /// `getColumnMeta` answers.
    ///
    /// The slot already holds the ordinal an enum is at runtime, written there
    /// by [`column_type_value`], so nothing is classified here: a description
    /// is of the statement and a statement is described once.
    fn nvs_core_db_column_type(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &COLUMN, "type")?;
        Ok(crate::instance::slot(receiver, DECLARED_AT))
    }
}

nvs_runtime::nvs_helper! {
    /// `$column->isNullable(): bool` — whether the column may hold NULL, which
    /// on this driver is always `true` and [`COLUMN_NULLABLE_DOC`] is where a
    /// program's author reads why.
    fn nvs_core_db_column_is_nullable(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &COLUMN, "isNullable")?;
        Ok(crate::instance::slot(receiver, NULLABLE_AT))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->has(string $name): bool` — whether the row carries this column.
    ///
    /// A NULL column is present, which is the whole point of asking: the
    /// typed readers answer `null` for both "this column is NULL" and nothing
    /// else, so this is where "there is no such column" is told from it.
    fn nvs_core_db_row_has(_ctx, args: [2]) {
        let columns = row_columns(args, "has")?;
        let name = column_name(&args[1], ROW_NAME, "has")?;
        Ok(Value::bool(columns.has_key(name)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->get(string $name): mixed` — one column, whatever `rule:core-classes/db-column-types`'s
    /// type map made of it, and the universal path the typed readers narrow.
    fn nvs_core_db_row_get(_ctx, args: [2]) {
        let columns = row_columns(args, "get")?;
        let name = column_name(&args[1], ROW_NAME, "get")?;
        let found = columns
            .get(name)
            .ok_or_else(|| unknown_column(ROW_NAME, "get", name, &columns))?;
        Ok(owned(found))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->toArray(): array<string, mixed>` — the whole row, replacing
    /// `FETCH_ASSOC`.
    ///
    /// The slot's own array under a second reference rather than a copy: an
    /// Novis array is a value with copy-on-write, so a caller that writes to
    /// what it got here separates it and the row is untouched, and a caller
    /// that only reads pays nothing at all.
    fn nvs_core_db_row_to_array(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &ROW, "toArray")?;
        Ok(owned(crate::instance::slot(receiver, COLUMNS_AT)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->string(string $name): ?string` — the text family alone, which
    /// [`ROW`]'s own docs state the rule for.
    fn nvs_core_db_row_string(_ctx, args: [2]) -> Value, owns nvs_runtime::NvsStr, at 1 {
        let (name, found) = typed_column(args, "string")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if value.as_str_bytes().is_none() {
            return Err(wrong_column_type("string", name, value, "`string`"));
        }
        Ok(super::owned(value))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->bytes(string $name): ?bytes` — [`nvs_core_db_row_string`]'s twin
    /// on `rule:types/bytes`'s other side.
    fn nvs_core_db_row_bytes(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "bytes")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if value.as_bytes().is_none() {
            return Err(wrong_column_type("bytes", name, value, "`bytes`"));
        }
        Ok(owned(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->int(string $name): ?int` — the signed half of `rule:types/arithmetic`'s one
    /// integer, and one of the two readers that cross.
    fn nvs_core_db_row_int(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "int")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        match requested_int(value) {
            Requested::Is(number) => Ok(Value::int(number)),
            Requested::Lossy(holds) => Err(column_out_of_range("int", name, &holds)),
            Requested::Mismatched => Err(wrong_column_type("int", name, value, "an integer")),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->uint(string $name): ?uint` — [`nvs_core_db_row_int`]'s unsigned
    /// twin, and what `BIGINT UNSIGNED` needs: PHP overflows that column to a
    /// `float` and stops comparing equal to itself.
    fn nvs_core_db_row_uint(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "uint")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        match requested_uint(value) {
            Requested::Is(number) => Ok(Value::uint(number)),
            Requested::Lossy(holds) => Err(column_out_of_range("uint", name, &holds)),
            Requested::Mismatched => Err(wrong_column_type("uint", name, value, "an integer")),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->float(string $name): ?float` — `FLOAT`, `REAL` and `DOUBLE`.
    ///
    /// A `DECIMAL` is refused rather than widened: that conversion is the one
    /// this whole type map exists to stop happening by accident.
    fn nvs_core_db_row_float(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "float")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        value
            .as_float()
            .map(Value::float)
            .ok_or_else(|| wrong_column_type("float", name, value, "`float`"))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->bool(string $name): ?bool` — `BOOLEAN` and `BIT(1)`, and on
    /// request `TINYINT(1)` as well.
    ///
    /// The one reader whose answer is not the column's natural type: MySQL and
    /// MariaDB have no boolean column at all, so `rule:core-classes/db-column-types` makes the *request* what
    /// converts a `0`/`1` integer here. [`requested_bool`] owns the rule and the
    /// stored `7` it refuses.
    fn nvs_core_db_row_bool(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "bool")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        match requested_bool(value) {
            Requested::Is(flag) => Ok(Value::bool(flag)),
            Requested::Lossy(holds) => Err(column_out_of_range("bool", name, &holds)),
            Requested::Mismatched => Err(wrong_column_type("bool", name, value, "`bool`")),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->decimal(string $name): ?decimal` — `rule:types/decimal`'s exact scalar, where
    /// PHP hands back a string and leaves the parsing to the caller.
    fn nvs_core_db_row_decimal(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "decimal")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        value
            .as_decimal()
            .map(Value::decimal)
            .ok_or_else(|| wrong_column_type("decimal", name, value, "`decimal`"))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->instant(string $name): ?Core\Time\Instant` — `TIMESTAMPTZ`,
    /// `datetimeoffset`, and every zone-less `DATETIME`, `TIMESTAMP` and
    /// `datetime2`.
    ///
    /// A column that carries its zone gives the `Core\Time\Instant`
    /// [`column_value`] built, returned as it is. A zone-less column gives a
    /// `Core\Time\DateTime` in the zone the connection declared, and
    /// [`crate::time::instant_of_datetime`] returns its moment
    /// (`rule:core-classes/db-column-types`).
    fn nvs_core_db_row_instant(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "instant")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if let Some(instant) = crate::time::instant_of_datetime(value) {
            return Ok(instant);
        }
        if !crate::instance::is_instance(value, &crate::time::INSTANT) {
            return Err(wrong_column_type(
                "instant",
                name,
                value,
                "a `Core\\Time\\Instant`",
            ));
        }
        Ok(owned(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->date(string $name): ?Core\Time\Date` — a `DATE`, and one of
    /// [`nvs_core_db_row_instant`]'s four.
    fn nvs_core_db_row_date(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "date")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if !crate::instance::is_instance(value, &crate::time::DATE) {
            return Err(wrong_column_type("date", name, value, "a `Core\\Time\\Date`"));
        }
        Ok(owned(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->time(string $name): ?Core\Time\TimeOfDay` — a `TIME`, and one of
    /// [`nvs_core_db_row_instant`]'s four.
    fn nvs_core_db_row_time(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "time")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if !crate::instance::is_instance(value, &crate::time::TIME_OF_DAY) {
            return Err(wrong_column_type(
                "time",
                name,
                value,
                "a `Core\\Time\\TimeOfDay`",
            ));
        }
        Ok(owned(value))
    }
}

nvs_runtime::nvs_helper! {
    /// `$row->uuid(string $name): ?Core\Uuid` — a native `UUID` column, and the
    /// last of [`nvs_core_db_row_instant`]'s four.
    fn nvs_core_db_row_uuid(_ctx, args: [2]) {
        let (name, found) = typed_column(args, "uuid")?;
        let Some(value) = found else {
            return Ok(Value::null());
        };
        if !crate::instance::is_instance(value, &crate::uuid::CLASS) {
            return Err(wrong_column_type("uuid", name, value, "a `Core\\Uuid`"));
        }
        Ok(owned(value))
    }
}

/// One of a [`WRITE`]'s three counts, read back out of its slot.
///
/// No reference is taken, unlike [`owned`]'s readers: every one of these slots
/// holds a `uint` or a `null`, and neither owns anything to retain.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot holding any other tag. All three are written
/// by [`nvs_core_db_connection_execute`] and by nothing else, so that is a
/// paste error in this crate rather than anything a program can cause.
pub(super) fn write_count(args: &[Value], member: &str, at: usize) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &WRITE, member)?;
    let held = crate::instance::slot(receiver, at);
    if held.as_uint().is_none() && held.tag() != Some(Tag::Null) {
        return Err(Fault::fatal(format!(
            "{WRITE_NAME}::{member} found tag {} in its `{}` slot",
            held.tag_byte(),
            WRITE.slots[at]
        )));
    }
    Ok(held)
}

nvs_runtime::nvs_helper! {
    /// `$write->affected(): uint` — how many rows the statement affected, and
    /// `0` where its kind reports no count at all.
    fn nvs_core_db_write_affected(_ctx, args: [1]) {
        write_count(args, "affected", AFFECTED_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$write->changed(): ?uint` — the same count as the server reported it,
    /// whose `null` is what [`nvs_core_db_write_affected`] folds to `0`.
    fn nvs_core_db_write_changed(_ctx, args: [1]) {
        write_count(args, "changed", CHANGED_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$write->lastId(): ?uint` — `rule:core-classes/db-statement-members`'s id, which on PostgreSQL is
    /// whatever a `RETURNING` clause handed back and belongs to this write
    /// rather than to the connection.
    fn nvs_core_db_write_last_id(_ctx, args: [1]) {
        write_count(args, "lastId", LAST_ID_AT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::{Ctx, Decimal, OutputSink};

    /// A described column is the three slots [`COLUMN`] declares, in the order
    /// its readers name — a paste error [`crate::instance::build`]'s arity
    /// assertion cannot catch, since all three are one class's.
    #[test]
    fn a_column_holds_its_label_its_type_and_its_nullability() {
        assert_eq!(COLUMN.slots, [LABEL_SLOT, DECLARED_SLOT, NULLABLE_SLOT]);
        assert_eq!(COLUMN.slot(LABEL_SLOT), LABEL_AT);
        assert_eq!(COLUMN.slot(DECLARED_SLOT), DECLARED_AT);
        assert_eq!(COLUMN.slot(NULLABLE_SLOT), NULLABLE_AT);
        assert_eq!(ROWS.slot(ROWS_COLUMNS_SLOT), ROWS_COLUMNS_AT);
    }

    /// Drops the one reference a member handed this frame, which is what a
    /// compiled caller owes for every value it was given.
    fn released(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the reference released here is the one this frame was \
                      handed, and nothing else holds it"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// The error for an unknown column lists every column of the row, and a statement may name
    /// them with long aliases.
    // covers: Core\Db\Row::get
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn an_unknown_column_of_a_wide_row_stops_at_the_memory_limit() {
        let mut columns = NvsArray::new();
        for at in 0..64 {
            let name = format!("{at}{}", "c".repeat(64 << 10));
            columns.set(NvsStr::new(name.as_bytes()), Value::null());
        }
        let most = crate::tests::limit::most_past_the_limit_in(|_| {
            drop(unknown_column(ROW_NAME, "get", b"missing", &columns));
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");
    }

    /// The error for a column of another type has the name of the column, and a statement may give
    /// it a very long alias.
    // covers: Core\Db\Row::int
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_name_of_a_column_of_another_type_stops_at_the_memory_limit() {
        let name = "c".repeat(4 << 20);
        let most = crate::tests::limit::most_past_the_limit_in(|_| {
            drop(wrong_column_type(
                "int",
                name.as_bytes(),
                Value::null(),
                "an integer",
            ));
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");
        let most = crate::tests::limit::most_past_the_limit_in(|_| {
            drop(column_out_of_range("int", name.as_bytes(), "7"));
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");
    }

    /// **`Core\Db\Column::name` answers the label the server described**, which
    /// is the alias wherever the select list wrote one — [`COLUMN_LABEL_DOC`]'s
    /// sentence, and the half of it a type-level case cannot reach.
    ///
    /// Asserted against a real engine on purpose. Every other `Core\Db` case in
    /// this crate asks what a member *declares*, and a label is not declared by
    /// anything here: it is what SQLite wrote into its own description of a
    /// prepared statement. A claim about it that never prepared one would be a
    /// claim about this crate's guess at the engine.
    ///
    /// Two claims, because either alone looks right: the engine describes the
    /// alias rather than the column, and the member hands that description on
    /// unchanged. The third column is the bound on the other side — one entry
    /// per column and never per label, so a description carrying two columns of
    /// one name keeps both.
    ///
    /// The `.nvst` half runs the same statements through a program and is where
    /// the member is reached the way a caller reaches it.
    // covers: Core\Db\Column::name
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_column_label_is_the_alias_a_real_statement_described() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query(
            "create table notes (id integer primary key, text text not null)",
            Vec::new(),
        )
        .expect("the schema is applied");

        // 1. What the engine described. `id` is renamed, `text` is not, and the
        //    third column carries a label the first column already has.
        let described: Vec<nvs_db::SqliteColumn> = conn
            .query("select id as reference, text, id from notes", Vec::new())
            .expect("the statement prepares")
            .columns()
            .to_vec();
        let labels: Vec<&str> = described
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        assert_eq!(
            labels,
            ["reference", "text", "id"],
            "an alias is what the server describes, and two columns may share one label"
        );

        // 2. What the member answers, over a column built exactly as
        //    `sqlite_described_columns` builds one. The other two slots are
        //    never read here, which is the point: a label is one slot.
        let mut ctx = Ctx::buffered();
        for expected in labels {
            let column = crate::instance::build(
                &COLUMN,
                [Value::text(expected), Value::int(0), Value::bool(true)],
            );
            let answered = nvs_runtime::call(nvs_core_db_column_name::HELPER, &mut ctx, &[column])
                .expect("`name` reads one slot and has nothing to throw");
            assert_eq!(
                answered.as_text(),
                Some(expected),
                "`name` answered something other than the label it was described with"
            );
            released(answered);
            released(column);
        }
    }

    /// **`Core\Db\Column::type` answers what the column was *declared* as**, and
    /// on this backend that is keyed off the schema's own type name rather than
    /// off the storage class a cell arrived in — [`COLUMN_DECLARED_DOC`]'s
    /// sentence, over a schema a real engine parsed.
    ///
    /// Asserted against a real engine for [`a_column_label_is_the_alias_a_real_statement_described`]'s
    /// reason, and the declarations below are chosen so that a map written one
    /// arm short prints plausibly: `datetime` is answered before `date` and
    /// `date` before `time`, a `json` column is `Text` on a backend with no JSON
    /// type of its own, and a column the statement works out was declared
    /// nowhere and is `Other`.
    ///
    /// The second half is the member: the ordinal [`column_type_value`] wrote
    /// into the slot is what a program matches on, and the member hands that on
    /// without classifying anything a second time.
    // covers: Core\Db\Column::type
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_column_case_is_what_a_real_schema_declared() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query(
            "create table notes (id integer, title text, weight real, paidAt datetime, \
             due date, active boolean, picture blob, price decimal(10, 2), badge uuid, \
             payload json)",
            Vec::new(),
        )
        .expect("the schema is applied");

        // 1. The declaration decides, over every family `rule:core-classes/db-column-types` names that this
        //    backend can carry.
        let described: Vec<nvs_db::SqliteColumn> = conn
            .query(
                "select id, title, weight, paidAt, due, active, picture, price, badge, \
                 payload, weight * 2 as doubled from notes",
                Vec::new(),
            )
            .expect("the statement prepares")
            .columns()
            .to_vec();
        let cases: Vec<&str> = described
            .iter()
            .map(|column| column_type_case(column.column_type()))
            .collect();
        assert_eq!(
            cases,
            [
                "Int", "Text", "Float", "DateTime", "Date", "Bool", "Bytes", "Decimal", "Uuid",
                "Text", "Other",
            ],
            "a declared type named a case this backend does not give it"
        );

        // 2. And the member answers the ordinal that case is at runtime, which
        //    is the only thing a program compares.
        let mut ctx = Ctx::buffered();
        for column in &described {
            let declared = column_type_value(column.column_type());
            let built = crate::instance::build(
                &COLUMN,
                [Value::text(&column.name), declared, Value::bool(true)],
            );
            let answered = nvs_runtime::call(nvs_core_db_column_type::HELPER, &mut ctx, &[built])
                .expect("`type` reads one slot and has nothing to throw");
            assert_eq!(
                answered.as_int(),
                declared.as_int(),
                "`type` answered an ordinal other than the case the column was described with"
            );
            released(built);
        }
    }

    /// **`Core\Db\Column::isNullable` answers `true` for every column a real
    /// statement described**, whatever that column was declared — the whole of
    /// [`COLUMN_NULLABLE_DOC`]'s sentence, and the only claim a program may
    /// make about this member today.
    ///
    /// Asserted against a real engine for
    /// [`a_column_label_is_the_alias_a_real_statement_described`]'s reason, and
    /// over four columns a driver keying off the declaration would have to
    /// disagree about: a primary key, a `not null` column, a column declared
    /// nothing at all, and one the statement works out. A stepped SQLite
    /// statement carries no nullability, so there is nothing to key off and all
    /// four are the same answer.
    ///
    /// Two claims, because either alone looks right: [`sqlite_described_columns`]
    /// is what writes the slot, and the member hands that slot on rather than
    /// deciding anything a second time. The count is the bound beside them —
    /// one entry per column, so a description losing a column would print an
    /// answer for every entry it kept.
    // covers: Core\Db\Column::isNullable
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn every_described_column_may_hold_null_whatever_it_was_declared() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query(
            "create table notes (id integer primary key, text text not null, note text)",
            Vec::new(),
        )
        .expect("the schema is applied");

        // 1. The description this crate builds from what the engine described.
        let columns: Vec<nvs_db::SqliteColumn> = conn
            .query(
                "select id, text, note, length(text) as size from notes",
                Vec::new(),
            )
            .expect("the statement prepares")
            .columns()
            .to_vec();
        let described = sqlite_described_columns(&columns);
        assert_eq!(
            described.count(),
            4,
            "one entry per column of the select list"
        );

        // 2. And the member over each of them, which is the only half a program
        //    can see. The element is borrowed from the array, so the frame owes
        //    nothing back here and the answer is the slot itself.
        let mut ctx = Ctx::buffered();
        for index in 0..4 {
            let column = described
                .get_index(index)
                .expect("a column this loop is walking is one the array carries");
            let answered =
                nvs_runtime::call(nvs_core_db_column_is_nullable::HELPER, &mut ctx, &[column])
                    .expect("`isNullable` reads one slot and has nothing to throw");
            assert_eq!(
                answered.as_bool(),
                Some(true),
                "a stepped statement describes no nullability, so every column may hold NULL"
            );
        }
    }

    /// One [`Requested`] answer as a word, so a case below reads as the sentence
    /// `rule:core-classes/db-column-types` writes rather than as a `match` arm.
    fn answered<T: std::fmt::Debug>(requested: &Requested<T>) -> String {
        match requested {
            Requested::Is(value) => format!("{value:?}"),
            Requested::Lossy(holds) => format!("throws — {holds}"),
            Requested::Mismatched => "throws — not that family".to_owned(),
        }
    }

    /// `rule:core-classes/db-column-types`'s first named crossing:
    /// **`TINYINT(1)` is naturally `int` and reads as `bool` on request, with a
    /// stored `7` throwing.**
    ///
    /// Both halves of that sentence, because either alone is a member that
    /// looks right. A reader that refused the crossing outright would be
    /// correct about the `7` and unusable against MySQL, which has no boolean
    /// column for `rule:core-classes/db-column-types` to map — `nvs_db::mysql`'s own type-map test pins
    /// `MYSQL_TYPE_TINY` as [`nvs_db::ColumnType::Int`] for that reason. A
    /// reader that took PHP's cast instead would be usable and would read a
    /// `7` as `true`, which is the lossy conversion `rule:core-classes/db-column-types` exists to refuse.
    ///
    /// The bound is asserted on both sides at once: `0` and `1` are the last
    /// accepted values and `2` is the first refused one, with `-1` the other
    /// end — a member stopping one entry early prints plausibly against either
    /// half alone. `7` is `rule:core-classes/db-column-types`'s own number and is in here under its own name.
    ///
    /// Asked of [`requested_bool`] rather than of `$row->bool()`, because that
    /// function is where the rule lives *and* is what `queryAs<T>`'s `bool`
    /// field reaches through [`converted`]: the two surfaces are asserted to
    /// agree below rather than tested twice.
    // covers: Core\Db\Row::bool
    #[test]
    fn tinyint_one_reads_int_and_bool_and_throws_for_a_stored_seven() {
        // `rule:core-classes/db-column-types` first: a `TINYINT(1)` is an `int` column, so the value a row
        // holds for one is an `int` and `->int()` reads it unchanged.
        for stored in [0_i64, 1, 7, -1] {
            let held = Value::int(stored);
            assert_eq!(
                answered(&requested_int(held)),
                format!("{stored}"),
                "the type map gives `TINYINT(1)` the `int` row, whatever it stores"
            );
        }

        // `rule:core-classes/db-column-types` second: the request converts, and only where it is lossless.
        for (stored, expected) in [
            (0_i64, "false"),
            (1, "true"),
            (7, "throws — 7, which is neither `0` nor `1`"),
            (2, "throws — 2, which is neither `0` nor `1`"),
            (-1, "throws — -1, which is neither `0` nor `1`"),
        ] {
            assert_eq!(
                answered(&requested_bool(Value::int(stored))),
                expected,
                "a `TINYINT(1)` storing {stored}, read as `bool`"
            );
            // The same column on a server that declared it `UNSIGNED`, which is
            // `rule:core-classes/db-column-types`'s `uint` row and the same question.
            if let Ok(unsigned) = u64::try_from(stored) {
                assert_eq!(
                    answered(&requested_bool(Value::uint(unsigned))),
                    expected,
                    "an unsigned `TINYINT(1)` storing {stored}, read as `bool`"
                );
            }
        }

        // And a real `BOOLEAN`/`BIT(1)`, which needs no crossing at all.
        for flag in [false, true] {
            assert_eq!(
                answered(&requested_bool(Value::bool(flag))),
                format!("{flag}")
            );
        }

        // The two surfaces `rule:core-classes/db-column-types` states the rule for once: a `Db\Row` reader and
        // a `#[Db\Derive]` field. A field is checked here through `converted`,
        // which is the whole of what `queryAs<T>` asks; that they route through
        // one function is the assertion, since a second copy would agree on the
        // day it was written and on nothing afterwards.
        assert!(
            matches!(
                converted(nvs_runtime::CodecTy::Bool, None, None, Value::int(1)),
                Ok(value) if value.as_bool() == Some(true)
            ),
            "a `bool` field over a `TINYINT(1)` holding 1 hydrates"
        );
        let refused = converted(nvs_runtime::CodecTy::Bool, None, None, Value::int(7))
            .expect_err("a `bool` field over a stored 7 is a conversion refusal");
        assert!(
            refused.contains("7, which is neither `0` nor `1`"),
            "the field quotes the reader's own wording: {refused}"
        );
    }

    /// **`Core\Db\Row::date` lends the day the row already holds**, and takes
    /// an instance of any other class for a refusal — the member is the lookup
    /// and the class check, and it builds nothing.
    ///
    /// Identity is the assertion a program cannot make: a reader that parsed
    /// the column a second time, or copied the object, would answer a day equal
    /// to this one on every case a `.nvst` can write. So what is compared here
    /// is the address, and the count of holders either side of the read — a
    /// member that answered without lending would free the row's own day under
    /// it on the first release.
    ///
    /// The refusal is asserted against `Core\Time\TimeOfDay`, which is the
    /// neighbour a check written as "is this one of the time classes" would let
    /// through: both are instances, both came out of a text column, and only
    /// the class tells them apart.
    // covers: Core\Db\Row::date
    #[test]
    fn a_day_is_lent_by_the_row_and_no_other_class_is_taken_for_one() {
        let mut ctx = Ctx::buffered();
        let day = crate::time::date_at(2026, 9, 3).expect("the third of September is a day");
        let clock =
            crate::time::time_of_day_at(9, 30, 0, 0).expect("half past nine is a clock reading");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"born"), day);
        columns.set(NvsStr::new(b"opens"), clock);
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. The day the row holds, lent rather than rebuilt: one address, and
        //    one holder more for as long as the caller has it.
        let held = day.obj_ptr().expect("a `Core\\Time\\Date` is an object");
        #[expect(
            unsafe_code,
            reason = "the day is alive for this whole test — the row holds it — \
                      so reading its header is reading a live object"
        )]
        let before = unsafe { nvs_runtime::NvsObj::refcount_of(held) };
        let name = Value::text("born");
        let answered = nvs_runtime::call(nvs_core_db_row_date::HELPER, &mut ctx, &[row, name])
            .expect("a `DATE` column is what `date` reads");
        assert_eq!(
            answered.obj_ptr(),
            Some(held),
            "`date` answered a different object from the one the row holds"
        );
        #[expect(
            unsafe_code,
            reason = "the same live object, read once the reader has answered"
        )]
        let lent = unsafe { nvs_runtime::NvsObj::refcount_of(held) };
        assert_eq!(
            lent,
            before + 1,
            "the answer is a reference the caller owes"
        );
        released(answered);
        released(name);

        // 2. The neighbouring class, which is an instance and is not a day.
        let other = Value::text("opens");
        nvs_runtime::call(nvs_core_db_row_date::HELPER, &mut ctx, &[row, other])
            .expect_err("a `TIME` column has no `date` reading");
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence");
        assert!(
            message.contains("opens") && message.contains("Date"),
            "the refusal names the column and the class it answers: {message}"
        );
        released(other);

        // 3. And the column with no value, which is an absence rather than a
        //    day the reader had to invent.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_date::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(nothing.tag(), Some(Tag::Null));
        released(absent);

        released(row);
    }

    /// **`Core\Db\Row::bytes` and `Core\Db\Row::string` do not span each
    /// other**, which is `rule:types/bytes` at the one boundary a database
    /// crosses: a `BLOB` column has no `string` reading and a `TEXT` column has
    /// no `bytes` one.
    ///
    /// Asserted as an agreement between the two readers rather than one answer
    /// each, because a reader that spanned would look right against every
    /// column whose octets happen to be text — which is most of them. The
    /// stored value below is `00 ff 80`, which no encoding reads, so a reader
    /// handing it over as a `string` would be handing over a `string` that
    /// breaks `rule:types/bytes`'s UTF-8 invariant.
    ///
    /// The refusal names the column, since that is the half a caller acts on,
    /// and it is read off the member rather than off [`wrong_column_type`]: the
    /// sentence is what a program catches.
    // covers: Core\Db\Row::bytes
    #[test]
    fn a_blob_column_and_a_text_column_do_not_read_as_each_other() {
        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        columns.set(
            NvsStr::new(b"photo"),
            Value::bytes(NvsStr::new(&[0x00, 0xff, 0x80])),
        );
        columns.set(NvsStr::new(b"label"), Value::text("a name"));
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. Each reader over its own column, and the octets come back as they
        //    were stored rather than as whatever they could be decoded into.
        let name = Value::text("photo");
        let answered = nvs_runtime::call(nvs_core_db_row_bytes::HELPER, &mut ctx, &[row, name])
            .expect("a `BLOB` column is what `bytes` reads");
        assert_eq!(
            answered.as_bytes(),
            Some(&[0x00, 0xff, 0x80][..]),
            "`bytes` answered something other than the octets the column holds"
        );
        released(answered);
        released(name);

        // 2. The refusals, both directions. Neither reader is a way into the
        //    other's column, and each names the column it was asked about.
        for (reader, column, member) in [
            (nvs_core_db_row_bytes::HELPER, "label", "bytes"),
            (nvs_core_db_row_string::HELPER, "photo", "string"),
        ] {
            let asked = Value::text(column);
            nvs_runtime::call(reader, &mut ctx, &[row, asked])
                .expect_err("the conversion keeps `bytes` and `string` apart in both directions");
            let message = ctx
                .take_pending()
                .expect("a refusal is a throw, and it carries a sentence");
            assert!(
                message.contains(column) && message.contains(member),
                "`{member}` over the `{column}` column said: {message}"
            );
            released(asked);
        }

        // 3. And the column with no value, which is an absence in both readers
        //    and never an empty buffer — the one answer that is not a refusal
        //    and not the octets.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_bytes::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(
            nothing.tag(),
            Some(Tag::Null),
            "a NULL `BLOB` column is `null` and not an empty buffer"
        );
        released(absent);

        released(row);
    }

    /// **`Core\Db\Row::decimal` and `Core\Db\Row::float` do not read each
    /// other's columns**, which is `rule:types/decimal` at the one boundary a
    /// database crosses: an exact number and a binary one are both numbers to
    /// the engine, and only the declared column type tells them apart.
    ///
    /// Asserted as an agreement between the two readers rather than one answer
    /// each, because a reader that spanned would look right against every value
    /// both types can hold — which is most of the ones anybody stores. The
    /// number below is `19.950`, which no `float` holds exactly, so a reader
    /// widening it would hand over a price a hundredth of a cent away from the
    /// stored one and go on printing plausibly.
    ///
    /// The scale is the half a `.nvst` cannot assert. `rule:types/decimal`
    /// carries scale for rendering and leaves equality alone, so `19.950` and
    /// `19.95` compare equal in a program and a reader that reduced the value
    /// would pass every case one can write; here the comparison is the
    /// [`nvs_runtime::Decimal`] itself, whose derived equality is the sign, the
    /// mantissa and the scale together.
    // covers: Core\Db\Row::decimal
    #[test]
    fn an_exact_column_and_a_float_column_do_not_read_as_each_other() {
        let mut ctx = Ctx::buffered();
        let stored = nvs_runtime::Decimal::parse("19.950").expect("`19.950` is an exact number");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"amount"), Value::decimal(stored));
        columns.set(NvsStr::new(b"rate"), Value::float(19.95));
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. The exact number, with the digits and the scale it was stored
        //    with, and nothing allocated to carry them.
        let name = Value::text("amount");
        let answered = nvs_runtime::call(nvs_core_db_row_decimal::HELPER, &mut ctx, &[row, name])
            .expect("a `DECIMAL` column is what `decimal` reads");
        assert_eq!(
            answered.as_decimal(),
            Some(stored),
            "`decimal` answered a number that renders differently from the stored one"
        );
        assert_eq!(
            answered.obj_ptr(),
            None,
            "a `decimal` is a scalar, so the answer is no object and owes no release"
        );
        released(answered);
        released(name);

        // 2. The refusals, both directions. Neither reader is a way into the
        //    other's column, and each names the column it was asked about.
        for (reader, column, member) in [
            (nvs_core_db_row_decimal::HELPER, "rate", "decimal"),
            (nvs_core_db_row_float::HELPER, "amount", "float"),
        ] {
            let asked = Value::text(column);
            nvs_runtime::call(reader, &mut ctx, &[row, asked])
                .expect_err("the conversion keeps `decimal` and `float` apart in both directions");
            let message = ctx
                .take_pending()
                .expect("a refusal is a throw, and it carries a sentence");
            assert!(
                message.contains(column) && message.contains(member),
                "`{member}` over the `{column}` column said: {message}"
            );
            released(asked);
        }

        // 3. And the column with no value, which is an absence rather than the
        //    zero a number column makes so easy to answer instead.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_decimal::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(
            nothing.tag(),
            Some(Tag::Null),
            "a NULL `DECIMAL` column is `null` and not a zero"
        );
        released(absent);

        released(row);
    }

    /// **Reading `Core\Db\Row::time` again lends the same clock reading**, so a
    /// row read a million times holds one of them and not a million.
    ///
    /// That is the invariant this member's attack is written around and cannot
    /// assert: a program watching memory sees a number that stays flat, where
    /// the count of holders is the thing that actually has to stay flat. Here
    /// three reads are held at once and the count is read at each end — a
    /// member that copied would answer three addresses, and one that lent
    /// without counting would leave the row's own reading freed under it.
    ///
    /// The refusal is asserted against `Core\Time\Date`, which is the neighbour
    /// a check written as "is this one of the time classes" would let through:
    /// both are instances, both came out of a text column, and only the class
    /// tells them apart.
    // covers: Core\Db\Row::time
    #[test]
    fn three_reads_of_one_clock_reading_lend_it_three_times_and_copy_it_none() {
        let mut ctx = Ctx::buffered();
        let clock =
            crate::time::time_of_day_at(9, 30, 0, 0).expect("half past nine is a clock reading");
        let day = crate::time::date_at(2026, 9, 3).expect("the third of September is a day");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"opens"), clock);
        columns.set(NvsStr::new(b"born"), day);
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        let held = clock
            .obj_ptr()
            .expect("a `Core\\Time\\TimeOfDay` is an object");
        #[expect(
            unsafe_code,
            reason = "the reading is alive for this whole test — the row holds it — \
                      so reading its header is reading a live object"
        )]
        let before = unsafe { nvs_runtime::NvsObj::refcount_of(held) };

        // 1. Three reads, all held at once. One address, and one holder more
        //    for each answer the caller has not released yet.
        let mut answers = Vec::new();
        for _ in 0..3 {
            let name = Value::text("opens");
            let answered = nvs_runtime::call(nvs_core_db_row_time::HELPER, &mut ctx, &[row, name])
                .expect("a `TIME` column is what `time` reads");
            assert_eq!(
                answered.obj_ptr(),
                Some(held),
                "`time` answered a different object from the one the row holds"
            );
            answers.push(answered);
            released(name);
        }
        #[expect(
            unsafe_code,
            reason = "the same live object, read once three answers are outstanding"
        )]
        let lent = unsafe { nvs_runtime::NvsObj::refcount_of(held) };
        assert_eq!(
            lent,
            before + 3,
            "three answers are three references the caller owes"
        );
        for answered in answers {
            released(answered);
        }
        #[expect(
            unsafe_code,
            reason = "the row still holds the reading, so the object is live after every release"
        )]
        let given_back = unsafe { nvs_runtime::NvsObj::refcount_of(held) };
        assert_eq!(
            given_back, before,
            "releasing every answer leaves the row holding its own reading"
        );

        // 2. The neighbouring class, which is an instance and is not a clock
        //    reading.
        let other = Value::text("born");
        nvs_runtime::call(nvs_core_db_row_time::HELPER, &mut ctx, &[row, other])
            .expect_err("a `DATE` column has no `time` reading");
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence");
        assert!(
            message.contains("born") && message.contains("TimeOfDay"),
            "the refusal names the column and the class it answers: {message}"
        );
        released(other);

        // 3. And the column with no value, which is an absence rather than
        //    midnight, the reading a member inventing one would pick.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_time::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(nothing.tag(), Some(Tag::Null));
        released(absent);

        released(row);
    }

    /// **`Core\Db\Row::instant` returns the moment a row holds**, and refuses
    /// a `Core\Time\Date`, which is an instance and names no moment.
    ///
    /// The answer is read back through its own rendering, so a member
    /// returning the right class carrying some other moment fails here rather
    /// than passing on the class check alone.
    // covers: Core\Db\Row::instant
    #[test]
    fn instant_answers_the_moment_a_row_holds_and_refuses_a_date() {
        let mut ctx = Ctx::buffered();
        let moment = crate::time::instant_from_iso("2026-09-03T14:05:00Z")
            .expect("an RFC 3339 rendering is a moment");
        let day = crate::time::date_of_text("2026-09-03").expect("a `date` cell is a day");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"at"), moment);
        columns.set(NvsStr::new(b"born"), day);
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. The answer: the row's own object, carrying the moment it was
        //    built with.
        let held = moment
            .obj_ptr()
            .expect("a `Core\\Time\\Instant` is an object");
        let name = Value::text("at");
        let answered = nvs_runtime::call(nvs_core_db_row_instant::HELPER, &mut ctx, &[row, name])
            .expect("a `TIMESTAMPTZ` column is what `instant` reads");
        assert_eq!(
            answered.obj_ptr(),
            Some(held),
            "`instant` answered a different object from the one the row holds"
        );
        assert_eq!(
            crate::time::instant_iso(answered).as_deref(),
            Some("2026-09-03T14:05:00Z"),
            "the moment answered is the moment the row holds"
        );
        released(answered);
        released(name);

        // 2. A day, which is an instance and names no moment.
        let other = Value::text("born");
        nvs_runtime::call(nvs_core_db_row_instant::HELPER, &mut ctx, &[row, other])
            .expect_err("a day is not a moment");
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence");
        assert!(
            message.contains("born") && message.contains("Instant"),
            "the refusal names the column and the class it answers: {message}"
        );
        released(other);

        // 3. And the column with no value, which is an absence rather than the
        //    epoch, the moment a member inventing one would pick.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_instant::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(nothing.tag(), Some(Tag::Null));
        released(absent);

        released(row);
    }

    /// A zone-less column's `Core\Time\DateTime` was read in the declared
    /// zone, so `Row::instant` returns its moment: 14:05 at `+02:00` is
    /// 12:05 UTC (`rule:core-classes/db-column-types`).
    // covers: Core\Db\Row::instant
    #[test]
    fn a_zone_less_column_reads_as_an_instant_through_the_declared_zone() {
        let mut ctx = Ctx::buffered();
        let seen = crate::time::datetime_of_text("2026-09-03 14:05:00.123456", 7200)
            .expect("a `datetime` cell is a civil time");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"seen"), seen);
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        let name = Value::text("seen");
        let answered = nvs_runtime::call(nvs_core_db_row_instant::HELPER, &mut ctx, &[row, name])
            .expect("a zone-less column reads as an `Instant`");
        assert!(
            crate::instance::is_instance(answered, &crate::time::INSTANT),
            "the answer is a `Core\\Time\\Instant`"
        );
        assert_eq!(
            crate::time::instant_iso(answered).as_deref(),
            Some("2026-09-03T12:05:00.123456Z"),
            "the civil time is read at the declared offset"
        );
        released(answered);
        released(name);
        released(row);
    }

    /// A derived `Instant` property reads a zone-less column as `Row::instant`
    /// does, and a property of another class is left to [`hydrated`].
    // covers: Core\Db\Connection::queryAs
    #[test]
    fn a_derived_instant_property_reads_a_zone_less_column() {
        use nvs_runtime::CodecTy;

        let seen = crate::time::datetime_of_text("2026-09-03 14:05:00", -3600)
            .expect("a `datetime` cell is a civil time");

        let mut at = codec_field("seen", 0, CodecTy::ValueText);
        at.class = Some(crate::time::INSTANT.name.to_owned());
        let read = zone_less_instant(&at, seen).expect("an `Instant` property reads it");
        assert_eq!(
            crate::time::instant_iso(read).as_deref(),
            Some("2026-09-03T15:05:00Z"),
            "the civil time is read at the declared offset"
        );
        released(read);

        let mut other = codec_field("seen", 0, CodecTy::ValueText);
        other.class = Some(crate::time::DATETIME.name.to_owned());
        assert!(
            zone_less_instant(&other, seen).is_none(),
            "a `DateTime` property takes the column as it is"
        );
        released(hydrated(&other, seen).expect("a `DateTime` property still hydrates"));
        released(seen);
    }

    /// **`Core\Db\Row::uuid` answers an id and refuses every other class a
    /// column can hold**, which is the whole of what this member does past the
    /// lookup itself.
    ///
    /// One question asked of the four `Core`-owned classes a column is read as
    /// — an id, a moment, a calendar day and a clock reading — so a member
    /// checking "is this an instance" rather than "is this an id" fails here
    /// while answering plausibly row by row. No program reaches this shape: an
    /// engine hands a row the classes its own column types fold to, and no
    /// engine folds to all four in one table, where a row built here holds
    /// whatever it is given.
    ///
    /// The answer is asserted to be the row's own object, so a member building
    /// a second id out of the first fails rather than passing on the class
    /// check alone.
    // covers: Core\Db\Row::uuid
    #[test]
    fn uuid_answers_an_id_and_refuses_the_other_three_classes_a_column_holds() {
        let mut ctx = Ctx::buffered();
        let id = crate::uuid::of_text("3f2504e0-4f89-41d3-9a0c-0305e82c3301")
            .expect("a canonical rendering is an id");
        let moment = crate::time::instant_from_iso("2026-09-03T14:05:00Z")
            .expect("an RFC 3339 rendering is a moment");
        let day = crate::time::date_at(2026, 9, 3).expect("the third of September is a day");
        let clock =
            crate::time::time_of_day_at(9, 30, 0, 0).expect("half past nine is a clock reading");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"id"), id);
        columns.set(NvsStr::new(b"at"), moment);
        columns.set(NvsStr::new(b"born"), day);
        columns.set(NvsStr::new(b"opens"), clock);
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. The one column of the four that is an id, answered as the object
        //    the row itself holds.
        let name = Value::text("id");
        let answered = nvs_runtime::call(nvs_core_db_row_uuid::HELPER, &mut ctx, &[row, name])
            .expect("a `UUID` column is what `uuid` reads");
        assert_eq!(
            answered.obj_ptr(),
            id.obj_ptr(),
            "`uuid` answered an id the row does not hold"
        );
        released(answered);
        released(name);

        // 2. The other three, each an instance and none of them an id.
        for column in [b"at".as_slice(), b"born".as_slice(), b"opens".as_slice()] {
            let label = core::str::from_utf8(column).expect("these column names are ASCII");
            let other = Value::text(label);
            nvs_runtime::call(nvs_core_db_row_uuid::HELPER, &mut ctx, &[row, other])
                .expect_err("a reading of another class is not an id");
            let message = ctx
                .take_pending()
                .expect("a refusal is a throw, and it carries a sentence");
            assert!(
                message.contains(label) && message.contains("Uuid"),
                "the refusal names the column and the class it answers: {message}"
            );
            released(other);
        }

        // 3. And the column with no value, which is an absence rather than the
        //    nil id, the value a member inventing one would pick.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_uuid::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(nothing.tag(), Some(Tag::Null));
        released(absent);

        released(row);
    }

    /// **`Core\Db\Row::string` answers the row's own text rather than a copy
    /// of it**, so reading one column a million times costs the one allocation
    /// the row already made.
    ///
    /// Asserted on the address of the payload, which is the only thing that
    /// separates handing a value over from rebuilding it. A reader that copied
    /// the characters would answer the right text on every row and still turn
    /// a listing reading one column per row into a listing allocating one
    /// string per row — the cost `benches/members/core/Db-Row/string.nvs`
    /// declares as zero. No program can see the difference, which is why this
    /// half is pinned from Rust and the column types are pinned from Novis.
    // covers: Core\Db\Row::string
    #[test]
    fn string_answers_the_rows_own_text_rather_than_a_copy_of_it() {
        let mut ctx = Ctx::buffered();
        let stored = Value::text("Amélie");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"name"), stored);
        columns.set(NvsStr::new(b"empty"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);
        let held = stored
            .as_str_bytes()
            .map(<[u8]>::as_ptr)
            .expect("the column was built holding a text");

        // 1. Four reads of the one column, each answering the allocation the
        //    row itself holds.
        let name = Value::text("name");
        for _ in 0..4 {
            let answered =
                nvs_runtime::call(nvs_core_db_row_string::HELPER, &mut ctx, &[row, name])
                    .expect("a `TEXT` column is what `string` reads");
            assert_eq!(
                answered.as_str_bytes(),
                Some("Amélie".as_bytes()),
                "`string` answered something other than the text the column holds"
            );
            assert_eq!(
                answered.as_str_bytes().map(<[u8]>::as_ptr),
                Some(held),
                "`string` built a second copy of the text the row already holds"
            );
            released(answered);
        }
        released(name);

        // 2. And the column with no value, which is an absence rather than the
        //    empty text, the value a member inventing one would pick.
        let absent = Value::text("empty");
        let nothing = nvs_runtime::call(nvs_core_db_row_string::HELPER, &mut ctx, &[row, absent])
            .expect("a NULL column is read rather than refused");
        assert_eq!(nothing.tag(), Some(Tag::Null));
        released(absent);

        released(row);
    }

    /// **`Core\Db\Row::int` answers the whole signed range exactly, and never
    /// through a float**, so both ends of a `BIGINT` column come back as the
    /// numbers they were stored as.
    ///
    /// `i64::MAX` is where that is decided: the nearest `f64` to it is
    /// `9223372036854775808`, one past the column's own ceiling, so a reader
    /// converting through a double answers a number the column does not hold
    /// and stops comparing equal to itself. The float column below holds
    /// exactly that double and is refused rather than read as the ceiling,
    /// which is the same claim from the other side. No engine hands a row both
    /// of those at once, so the pair is built here.
    // covers: Core\Db\Row::int
    #[test]
    fn int_answers_the_whole_signed_range_and_never_through_a_float() {
        /// The four values a signed column is read at, which are its two ends
        /// and the two either side of zero.
        const ENDS: [(&[u8], i64); 4] = [
            (b"smallest", i64::MIN),
            (b"below", -1),
            (b"none", 0),
            (b"largest", i64::MAX),
        ];

        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        for (label, stored) in ENDS {
            columns.set(NvsStr::new(label), Value::int(stored));
        }
        columns.set(NvsStr::new(b"near"), Value::float(9223372036854775808.0));
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. Each end of the range, answered as the number the column holds.
        for (label, stored) in ENDS {
            #[expect(clippy::disallowed_methods, reason = "the test's labels are ASCII")]
            let name = Value::str(NvsStr::new(label));
            let answered = nvs_runtime::call(nvs_core_db_row_int::HELPER, &mut ctx, &[row, name])
                .expect("an integer column is what `int` reads");
            assert_eq!(
                answered.as_int(),
                Some(stored),
                "`int` answered something other than the number the column holds"
            );
            released(name);
        }

        // 2. And the nearest double to the ceiling, which is a fractional
        //    column however round its value is.
        let near = Value::text("near");
        nvs_runtime::call(nvs_core_db_row_int::HELPER, &mut ctx, &[row, near])
            .expect_err("a `REAL` column is not an integer, whatever it holds");
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence");
        assert!(
            message.contains("near"),
            "the refusal names the column it was asked about: {message}"
        );
        released(near);

        released(row);
    }

    /// **`Core\Db\Row::uint` tells a negative value apart from a column that
    /// is no integer at all**, which are the two refusals it has and the one
    /// distinction a caller acts on.
    ///
    /// Both arrive as a `LogicError`, so a program catching them sees one
    /// thing and the sentence is the whole difference: the first says what the
    /// column holds and where the reader stops, and the second says what the
    /// column is. A reader answering [`wrong_column_type`] for a negative
    /// number would send a caller looking for a column of another type, when
    /// the column is right and `Core\Db\Row::int` is the reader for it.
    // covers: Core\Db\Row::uint
    #[test]
    fn uint_tells_a_negative_value_apart_from_a_column_that_is_no_integer() {
        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"size"), Value::int(18432));
        columns.set(NvsStr::new(b"owed"), Value::int(-1));
        columns.set(NvsStr::new(b"label"), Value::text("18432"));
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. The column this reader answers, which is a signed one that is not
        //    negative.
        let name = Value::text("size");
        let answered = nvs_runtime::call(nvs_core_db_row_uint::HELPER, &mut ctx, &[row, name])
            .expect("a signed column that is not negative has a `uint` reading");
        assert_eq!(answered.as_uint(), Some(18432));
        released(name);

        // 2. The two refusals, read off the member as a program catches them.
        let mut said = Vec::new();
        for column in ["owed", "label"] {
            let asked = Value::text(column);
            nvs_runtime::call(nvs_core_db_row_uint::HELPER, &mut ctx, &[row, asked])
                .expect_err("neither a negative number nor a text is a `uint`");
            said.push(
                ctx.take_pending()
                    .expect("a refusal is a throw, and it carries a sentence"),
            );
            released(asked);
        }
        assert!(
            said[0].contains("-1") && said[0].contains("floor"),
            "the negative column's refusal says what it holds and where `uint` stops: {}",
            said[0]
        );
        assert!(
            said[1].contains("an integer") && !said[1].contains("floor"),
            "the text column's refusal says what the column is: {}",
            said[1]
        );

        released(row);
    }

    /// **`Core\Db\Row::get` answers the column's value with its own tag, and
    /// lends the row's allocation rather than copying it.**
    ///
    /// The tag is what the program's `as` then reads, so this member narrowing
    /// anything — widening every number to `float`, rendering everything as
    /// text — would be invisible on a line that only prints the result and
    /// would lose the exactness of a `DECIMAL` column on one that does not.
    /// Each family is stored here and read back for the tag it went in with.
    ///
    /// The lending is the half a `.nvst` cannot see: a copy compares equal to
    /// the original under every comparison a program can write, and this
    /// member is the one path the typed readers all narrow, so a copy here
    /// would be one allocation per column read anywhere.
    // covers: Core\Db\Row::get
    #[test]
    fn get_answers_the_columns_own_tag_and_lends_the_rows_allocation() {
        let mut ctx = Ctx::buffered();
        let text = Value::text("north field");
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"label"), text);
        columns.set(NvsStr::new(b"seats"), Value::int(7));
        columns.set(NvsStr::new(b"folders"), Value::uint(7));
        columns.set(NvsStr::new(b"share"), Value::float(2.5));
        columns.set(
            NvsStr::new(b"price"),
            Value::decimal(Decimal::parse("7.25").expect("`7.25` is an exact number")),
        );
        columns.set(NvsStr::new(b"open"), Value::bool(true));
        columns.set(NvsStr::new(b"missed"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. Every family, answered under the tag it was stored with. Nothing
        //    here is converted on the way out.
        for (column, tag) in [
            ("label", Tag::Str),
            ("seats", Tag::Int),
            ("folders", Tag::Uint),
            ("share", Tag::Float),
            ("price", Tag::Decimal),
            ("open", Tag::Bool),
            ("missed", Tag::Null),
        ] {
            let name = Value::text(column);
            let answered = nvs_runtime::call(nvs_core_db_row_get::HELPER, &mut ctx, &[row, name])
                .expect("every column the row carries is one this member answers");
            assert_eq!(
                answered.tag(),
                Some(tag),
                "`get` answered `{column}` under a tag the column was not stored with"
            );
            released(answered);
            released(name);
        }

        // 2. The text column again, which is the row's own allocation rather
        //    than a second copy of it.
        let held = text
            .as_str_bytes()
            .map(<[u8]>::as_ptr)
            .expect("the column was built holding a text");
        let label = Value::text("label");
        let answered = nvs_runtime::call(nvs_core_db_row_get::HELPER, &mut ctx, &[row, label])
            .expect("a `TEXT` column is one this member answers");
        assert_eq!(
            answered.as_str_bytes().map(<[u8]>::as_ptr),
            Some(held),
            "`get` built a second copy of the text the row already holds"
        );
        released(answered);
        released(label);

        // 3. And the name that is no column, which is the one refusal this
        //    member has — `Core\Db\Row::has` answers `false` for it instead.
        let missing = Value::text("missing");
        nvs_runtime::call(nvs_core_db_row_get::HELPER, &mut ctx, &[row, missing])
            .expect_err("a name the row does not carry is refused rather than answered");
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence");
        assert!(
            message.contains("missing"),
            "the refusal names the column it was asked about: {message}"
        );
        released(missing);

        released(row);
    }

    /// **`Core\Db\Row::toArray` lends the row its own array rather than
    /// copying it**, and takes the reference back when the caller drops it.
    ///
    /// That is the member's whole cost, and it is the half a `.nvst` cannot
    /// see: a copy compares equal to the original under every comparison a
    /// program can write, so a member copying here would print correctly in
    /// every case while costing one array of the row's width per call — and a
    /// request rendering a result set as JSON calls this once per row.
    ///
    /// The count is asserted on both sides of the release, because a member
    /// that retained and never gave the reference back reads exactly like this
    /// one until the answer is dropped. The second reference is also what
    /// makes a caller's write copy instead of reaching the row, so the two
    /// counts are the proof under the program-level separation.
    ///
    /// The row is read once more at the end, since a member that moved the
    /// slot out rather than lending it would leave the row empty and still
    /// pass everything above.
    // covers: Core\Db\Row::toArray
    #[test]
    fn to_array_lends_the_rows_own_columns_and_takes_the_reference_back() {
        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"label"), Value::text("north field"));
        columns.set(NvsStr::new(b"seats"), Value::int(7));
        columns.set(NvsStr::new(b"missed"), Value::null());
        let stored = Value::array(columns);
        let array = stored
            .array_ptr()
            .expect("a row is built over the array of its columns");
        let row = crate::instance::build(&ROW, [stored]);

        #[expect(
            unsafe_code,
            reason = "the row this frame built holds the array, so it is live \
                      until the row is released at the end"
        )]
        let before = unsafe { NvsArray::refcount_of(array) };

        let whole = nvs_runtime::call(nvs_core_db_row_to_array::HELPER, &mut ctx, &[row])
            .expect("a row answers the columns it carries");
        assert_eq!(
            whole.array_ptr(),
            Some(array),
            "`toArray` built a second copy of the columns the row already holds"
        );

        #[expect(
            unsafe_code,
            reason = "the row holds the array and this frame holds the answer, \
                      so both references are live here"
        )]
        let held = unsafe { NvsArray::refcount_of(array) };
        assert_eq!(
            held,
            before + 1,
            "the answer outlives the call, so the member retained before it \
             answered, and that second reference is what makes a caller's \
             write separate a copy rather than reach into the row"
        );

        released(whole);

        #[expect(
            unsafe_code,
            reason = "the row is this frame's and is released below, so its \
                      array is still live"
        )]
        let after = unsafe { NvsArray::refcount_of(array) };
        assert_eq!(
            after, before,
            "dropping the answer gives back exactly the one reference it took, \
             so a request answering a result set row by row neither leaks the \
             arrays nor frees one the row is still read from"
        );

        let label = Value::text("label");
        let answered = nvs_runtime::call(nvs_core_db_row_get::HELPER, &mut ctx, &[row, label])
            .expect("the row still carries the column it lent out");
        assert_eq!(
            answered.as_str_bytes(),
            Some("north field".as_bytes()),
            "the row lost a column by answering the whole of itself"
        );
        released(answered);
        released(label);

        released(row);
    }

    /// **`Core\Db\Row::has` tells a column holding NULL from one the row does
    /// not carry**, and answers for both rather than throwing.
    ///
    /// That distinction is the member's whole reason to exist, and down here
    /// it is one the row's own storage has to keep: a column with no value is
    /// a key whose value is `Value::null()`, and an absent column is no key at
    /// all. A lookup treating a null value as a missing key answers `false`
    /// for both and passes every case whose columns all have values.
    ///
    /// The other half is that no answer leaves anything behind. This member
    /// declares no error, so a caller has no reason to look for a pending
    /// throw after one, and a refusal parked in the context would surface
    /// later as some other member's.
    // covers: Core\Db\Row::has
    #[test]
    fn has_tells_a_null_column_from_one_the_row_does_not_carry() {
        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        columns.set(NvsStr::new(b"on_hand"), Value::int(40));
        columns.set(NvsStr::new(b"missed"), Value::null());
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        for (column, present) in [
            ("on_hand", true),
            ("missed", true),
            ("price", false),
            ("on_hand ", false),
            ("", false),
        ] {
            let name = Value::text(column);
            let answered = nvs_runtime::call(nvs_core_db_row_has::HELPER, &mut ctx, &[row, name])
                .expect("`has` answers every name it is given and throws for none");
            assert_eq!(
                answered.as_bool(),
                Some(present),
                "`has` over `{column}` answered the wrong way"
            );
            assert_eq!(
                answered.obj_ptr(),
                None,
                "a `bool` is a scalar, so the answer is no object and owes no release"
            );
            assert!(
                ctx.take_pending().is_none(),
                "`has` parked a throw its caller has no reason to look for"
            );
            released(name);
        }

        released(row);
    }

    /// **`Core\Db\Row::float` answers the bits the column holds**, so a value
    /// that survives a round trip through the reader is the stored one and not
    /// something that merely renders the same.
    ///
    /// `-0.0` is where that is decided, and it is the half a `.nvst` cannot
    /// assert: it compares equal to `0.0` under every comparison a program can
    /// write, and it prints as `0`, so a reader that dropped the sign passes
    /// every case one can author. The sign is what `1.0 / value` is read off
    /// later, so losing it turns an infinity's direction around. The three
    /// beside it are the values a rounding reader would move — a fraction with
    /// no exact binary form, the widest double, and the smallest one above
    /// zero, which carries a single bit of mantissa.
    ///
    /// The whole-number columns are the same claim from the other side. A
    /// `BIGINT` holding `7` renders exactly as this reader's own `7.0` would,
    /// and `rule:core-classes/db-column-types` gives it `->int` and no reading
    /// here.
    // covers: Core\Db\Row::float
    #[test]
    fn float_answers_the_stored_bits_and_never_a_value_that_renders_the_same() {
        /// The four values a floating-point column is read at. The last is
        /// `f64`'s smallest positive value, written as the one mantissa bit it
        /// is so that no literal rounds it on the way in.
        const STORED: [(&[u8], f64); 4] = [
            (b"unsigned_zero", -0.0),
            (b"tenth", 0.1),
            (b"widest", f64::MAX),
            (b"least", f64::from_bits(1)),
        ];

        let mut ctx = Ctx::buffered();
        let mut columns = NvsArray::new();
        for (label, held) in STORED {
            columns.set(NvsStr::new(label), Value::float(held));
        }
        columns.set(NvsStr::new(b"seats"), Value::int(7));
        columns.set(NvsStr::new(b"folders"), Value::uint(7));
        let row = crate::instance::build(&ROW, [Value::array(columns)]);

        // 1. Each value, answered as the bits the column holds rather than as
        //    a number that prints the same.
        for (label, held) in STORED {
            #[expect(clippy::disallowed_methods, reason = "the test's labels are ASCII")]
            let name = Value::str(NvsStr::new(label));
            let answered = nvs_runtime::call(nvs_core_db_row_float::HELPER, &mut ctx, &[row, name])
                .expect("a floating-point column is what `float` reads");
            assert_eq!(
                answered.as_float().map(f64::to_bits),
                Some(held.to_bits()),
                "`float` answered a value whose bits are not the column's own"
            );
            released(name);
        }

        // 2. And the two whole-number columns, which hold a round seven and
        //    have a reader each that is not this one.
        for column in ["seats", "folders"] {
            let asked = Value::text(column);
            nvs_runtime::call(nvs_core_db_row_float::HELPER, &mut ctx, &[row, asked])
                .expect_err("an integer column is no floating-point one, however round it reads");
            let message = ctx
                .take_pending()
                .expect("a refusal is a throw, and it carries a sentence");
            assert!(
                message.contains(column),
                "the refusal names the column it was asked about: {message}"
            );
            released(asked);
        }

        released(row);
    }

    /// `rule:core-classes/db-column-types`'s second named crossing: **a `BIGINT UNSIGNED` past `i64::MAX` reads
    /// as `uint` and throws for `int`.**
    ///
    /// The bound on both sides, at the one value where it falls: `i64::MAX`
    /// itself crosses and `i64::MAX + 1` does not. A driver reading the column
    /// through PHP's `int` loses that value to a `float` and stops comparing
    /// equal to itself, which is the defect `rule:core-classes/db-column-types`'s `uint` row exists for — and a
    /// range check written one off would pass every test that named only the
    /// obvious `u64::MAX`.
    ///
    /// The other direction is the same rule and is asserted beside it, since
    /// `int` and `uint` are `rule:types/arithmetic`'s one integer read two ways: a
    /// negative `BIGINT` has no `uint` reading, and `0` is the bound there.
    #[test]
    fn bigint_unsigned_past_i64_max_reads_uint_and_throws_for_int() {
        /// Where `int` stops and `uint` keeps going, which is the one value
        /// this bound falls at.
        const CEILING: u64 = i64::MAX.cast_unsigned();

        for (stored, as_uint, as_int) in [
            (0_u64, "0", "0"),
            (CEILING, "9223372036854775807", "9223372036854775807"),
            (
                CEILING + 1,
                "9223372036854775808",
                "throws — 9223372036854775808, which is past `int`'s ceiling",
            ),
            (
                u64::MAX,
                "18446744073709551615",
                "throws — 18446744073709551615, which is past `int`'s ceiling",
            ),
        ] {
            let held = Value::uint(stored);
            assert_eq!(
                answered(&requested_uint(held)),
                as_uint,
                "a `BIGINT UNSIGNED` holding {stored} is `uint`'s own row"
            );
            assert_eq!(
                answered(&requested_int(held)),
                as_int,
                "the same column asked for `int`"
            );
        }

        for (stored, as_uint) in [
            (0_i64, "0"),
            (-1, "throws — -1, which is below `uint`'s floor"),
            (
                i64::MIN,
                "throws — -9223372036854775808, which is below `uint`'s floor",
            ),
        ] {
            assert_eq!(
                answered(&requested_uint(Value::int(stored))),
                as_uint,
                "a signed `BIGINT` holding {stored}, asked for `uint`"
            );
        }

        // Neither reading is a way into a column of another family: `rule:core-classes/db-column-types`'s
        // crossings are between `int` and `uint` and nowhere else.
        for held in [
            Value::float(1.0),
            Value::decimal(Decimal::parse("1").expect("`1` is a decimal")),
            Value::bool(true),
        ] {
            assert!(
                matches!(requested_int(held), Requested::Mismatched),
                "{held:?} is not an integer column"
            );
            assert!(matches!(requested_uint(held), Requested::Mismatched));
        }
    }

    /// `rule:core-classes/db-column-types`'s third named crossing, which is the one that is not a crossing: **a
    /// `DECIMAL` refuses a `float` field**, since
    /// `rule:types/decimal` keeps the two
    /// apart.
    ///
    /// This is the defect `rule:core-classes/db-column-types` exists to close, at the hydration boundary. PDO
    /// hands a `DECIMAL` back as a string on every driver it has, and the PHP
    /// code that follows compares a price with `==` and gets away with it until
    /// a value stops surviving the `float` it is silently coerced through. So
    /// the refusal is asserted at a value where the widening is *invisible* —
    /// `0.1` has no exact `float` and `1` has one — because a check written
    /// against a value that already fails to round-trip would pass over a
    /// codec that widened whenever it could.
    ///
    /// Both directions, since `rule:types/decimal` keeps them apart in both: a `FLOAT`
    /// column has no `decimal` field either, and `->decimal()` is the reader
    /// the exact column has.
    #[test]
    fn a_decimal_into_a_float_field_throws() {
        use nvs_runtime::CodecTy;

        for text in ["1", "0.1", "-12345678901234567890.12", "0"] {
            let exact = Decimal::parse(text).expect("a decimal literal");
            let refused = converted(CodecTy::Float, None, None, Value::decimal(exact))
                .expect_err("a `float` field over a `DECIMAL` is refused whatever it holds");
            assert!(
                refused.contains("`float`"),
                "the refusal names the field's declared type: {refused}"
            );

            // The column's own field type still hydrates it, so what is being
            // pinned is the crossing and not the column.
            assert!(
                converted(CodecTy::Mixed, None, None, Value::decimal(exact)).is_ok(),
                "`mixed` takes whatever the column held"
            );
        }

        // The other side of `rule:types/decimal`'s wall, and the reason this is a
        // `Mismatched` rather than a range: there is no `DECIMAL` a `float`
        // field takes and no `FLOAT` a `decimal` field takes, at any value.
        let refused = converted(CodecTy::Float, None, None, Value::int(1))
            .expect_err("the conversion has no int-widens-to-float crossing either");
        assert!(refused.contains("`float`"), "{refused}");
    }

    /// One [`nvs_runtime::CodecField`], with the properties this file's cases
    /// never vary spelled once.
    fn codec_field(key: &str, param: usize, ty: nvs_runtime::CodecTy) -> nvs_runtime::CodecField {
        nvs_runtime::CodecField {
            key: key.to_owned(),
            slot: param,
            param: Some(param),
            ty,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        }
    }

    /// `rule:types/single-value-types`'s set of allowed values, read out of a
    /// column: the base type is read first, and a value outside the set is an
    /// issue worded as the checked conversion's run-time message, for a field
    /// and for a list's element alike.
    #[test]
    fn a_row_decode_checks_an_allowed_value_set() {
        use nvs_runtime::{AllowedValues, CodecElement, CodecTy};

        let mut status = codec_field("status", 0, CodecTy::Str);
        status.allowed = Some(AllowedValues::Str(vec![
            "draft".to_owned(),
            "live".to_owned(),
        ]));

        let live = Value::text("live");
        released(hydrated(&status, live).expect("a value in the set hydrates"));
        released(live);

        let gone = Value::text("gone");
        let refused = hydrated(&status, gone).expect_err("a value outside the set is refused");
        assert_eq!(
            refused,
            r#"a `string` of 4 bytes is not one of `"draft"`, `"live"`"#
        );
        released(gone);

        // The base type is still asked first, so a number in a text field is
        // the ordinary wrong-type issue.
        let refused = hydrated(&status, Value::int(3)).expect_err("an int is not a string");
        assert!(refused.contains("`string`"), "{refused}");

        let mut level = codec_field("level", 1, CodecTy::Int);
        level.allowed = Some(AllowedValues::Int(vec![1, 2, 3]));
        assert!(hydrated(&level, Value::int(2)).is_ok(), "2 is in the set");
        let refused = hydrated(&level, Value::int(7)).expect_err("7 is not in the set");
        assert_eq!(refused, "`7` is not one of `1`, `2`, `3`");

        // An `array<"a"|"b">` column checks every element against the set.
        let mut tags = codec_field("tags", 2, CodecTy::List);
        tags.element = Some(CodecElement::leaf(CodecTy::Str));
        tags.allowed = Some(AllowedValues::Str(vec!["a".to_owned(), "b".to_owned()]));
        let mut list = NvsArray::new();
        list.append(Value::text("a"));
        list.append(Value::text("z"));
        let held = Value::array(list);
        let refused = hydrated(&tags, held).expect_err("one element is outside the set");
        assert_eq!(
            refused,
            r#"element 1: a `string` of 1 byte is not one of `"a"`, `"b"`"#
        );
        released(held);
    }

    /// `rule:core-classes/derive-property-list`'s `array<?T>` in a row: a NULL
    /// element of a PostgreSQL array column reads as `null` where the element is
    /// `?T`, and is one issue naming its position where it is not.
    #[test]
    fn a_row_list_field_reads_a_null_element() {
        use nvs_runtime::{CodecElement, CodecTy};

        let mut list = NvsArray::new();
        list.append(Value::int(1));
        list.append(Value::null());
        list.append(Value::int(3));
        let held = Value::array(list);

        let mut counts = codec_field("counts", 0, CodecTy::List);
        counts.element = Some(CodecElement::nullable_leaf(CodecTy::Int));
        let read = hydrated(&counts, held).expect("an `array<?int>` takes a NULL element");
        let elements = crate::arr::borrowed(read.array_ptr().expect("the column is a list"));
        let tags: Vec<Option<Tag>> = (0..3)
            .map(|slot| elements.value_at(slot).and_then(Value::tag))
            .collect();
        assert_eq!(tags, [Some(Tag::Int), Some(Tag::Null), Some(Tag::Int)]);

        let mut plain = codec_field("plain", 1, CodecTy::List);
        plain.element = Some(CodecElement::leaf(CodecTy::Int));
        let refused = hydrated(&plain, held).expect_err("an `array<int>` has no `null` element");
        assert!(
            refused.starts_with("element 1: the element is SQL NULL"),
            "{refused}"
        );
        released(read);
        released(held);
    }

    /// `rule:core-classes/db-column-types`: each element of a list property has
    /// the declared element type, also where the column's element has another
    /// one. The row's own column does not change.
    #[test]
    fn a_row_list_field_gives_each_element_its_declared_type() {
        use nvs_runtime::{CodecElement, CodecTy};

        let tags = |list: Value| -> Vec<Option<Tag>> {
            let elements = crate::arr::borrowed(list.array_ptr().expect("a list"));
            (0..3)
                .map(|slot| elements.value_at(slot).and_then(Value::tag))
                .collect()
        };
        let mut list = NvsArray::new();
        list.append(Value::null());
        list.append(Value::int(1));
        list.append(Value::int(0));
        let held = Value::array(list);

        let mut field = codec_field("flags", 0, CodecTy::List);
        for (ty, tag) in [(CodecTy::Bool, Tag::Bool), (CodecTy::Uint, Tag::Uint)] {
            field.element = Some(CodecElement::nullable_leaf(ty));
            let read = hydrated(&field, held).expect("each element converts");
            assert_eq!(tags(read), [Some(Tag::Null), Some(tag), Some(tag)]);
            released(read);
        }
        assert_eq!(
            tags(held),
            [Some(Tag::Null), Some(Tag::Int), Some(Tag::Int)],
            "the row keeps the column"
        );

        field.element = Some(CodecElement::nullable_leaf(CodecTy::Int));
        let same = hydrated(&field, held).expect("each element is an `int`");
        assert_eq!(same.array_ptr(), held.array_ptr(), "no copy is made");
        released(same);
        released(held);
    }

    /// `rule:core-classes/db-column-types`'s refusal for
    /// `queryAs<T>`: a wrong type, a missing column or a NULL in a field
    /// declared non-nullable throws **naming every offending column, not the
    /// first**.
    ///
    /// The three conditions are named in one sentence of that rule and they reach
    /// [`hydrate`] by three different routes — a value the field's declared type
    /// refuses, a key the row has no entry for at all, and a `Tag::Null` that
    /// only a `?T` field takes — so a codec that accumulated on one route and
    /// returned early on another passes any case that asks about one of them.
    /// Asked here as a **count**: three fields are wrong and three issues come
    /// back, which is the assertion a per-condition case cannot make.
    ///
    /// Naming the column is the item rather than a nicety. `rule:core-classes/db-column-types` has field names
    /// match column names exactly and `AS` as the way to rename, so at a table
    /// of forty columns the path is the only thing separating "one of these did
    /// not match" from a fix — `rule:core-classes/derive-reports-every-field`
    /// is where the `issues` list this reads back is specified, and the throw is
    /// a `ParseError` for the reason [`hydrate`]'s own docs give.
    ///
    /// The member this is the Rust side of is `queryAs`: hydration is the whole
    /// of what it adds to `query`, and [`hydrate`] is where a row becomes the
    /// class the call site wrote. The `.nvst` half runs the same construction
    /// through a program, where the refusal is caught by name.
    // covers: Core\Db\Connection::queryAs
    #[test]
    fn query_as_throws_naming_the_column_for_a_mismatch_a_missing_column_and_a_null() {
        use nvs_runtime::CodecTy;

        // A descriptor is identified by its address, so the table is boxed and
        // never moves. It is dropped at the end of the test, after every value
        // made from it.
        let mut table = Box::new(nvs_runtime::ClassTable::new());
        let id = table.define("Account", &["id", "name", "at"], &[]);
        table.set_db_codec(
            id,
            vec![
                codec_field("id", 0, CodecTy::Int),
                codec_field("name", 1, CodecTy::Str),
                codec_field("at", 2, CodecTy::Str),
            ],
            3,
            vec![std::ptr::null(); 3],
        );
        let class = table.desc(id);

        // The row three of whose columns are wrong in three different ways, and
        // the fourth — `id` is present and is a string where the field declares
        // `int`; `name` is absent outright; `at` is SQL NULL against a field
        // that is not `?T`. Nothing here is right, which is the point: a codec
        // reporting the first would answer one of the three.
        let mut row = NvsArray::new();
        row.set(NvsStr::new(b"id"), Value::text("7"));
        row.set(NvsStr::new(b"at"), Value::null());

        #[expect(
            unsafe_code,
            reason = "the boxed table lives to the end of the test, so the descriptor is live"
        )]
        let refused = unsafe {
            hydrate(&mut Ctx::new(OutputSink::Sink), class, &row)
                .expect_err("a row with three offending columns throws and never reaches `new`")
        };

        let Fault::ThrownWithSlots(ThrownClass::Parse, message, slots) = refused else {
            panic!(
                "a mismatch is `rule:core-classes/derive-reports-every-field`'s `ParseError` carrying `issues`"
            )
        };
        assert!(
            message.contains("3 column(s) of `Account`"),
            "the summary counts what the list carries: {message}"
        );

        let [(slot, issues)] = *slots else {
            panic!("one slot, and it is `issues`")
        };
        assert_eq!(slot, nvs_runtime::ISSUES_SLOT);
        let list = crate::arr::borrowed(issues.array_ptr().expect("`issues` is an `array<Issue>`"));
        assert_eq!(
            list.count(),
            3,
            "every offending column at once, which is what a form needs to \
             report all four bad fields rather than the first"
        );

        // `rule:core-classes/derive-reports-every-field`'s `path` is the column, and the order is the field
        // declaration order — read off `crate::issue::FIELDS`' slot order
        // rather than guessed, since that agreement is the one that would fail
        // silently.
        let paths: Vec<String> = (0..3)
            .map(|index| {
                let issue = list
                    .get_index(index)
                    .expect("every position of the list holds an issue");
                let object = issue.obj_ptr().expect("an issue is a shape value");
                let path = crate::instance::slot(object, 1);
                String::from_utf8_lossy(path.as_str_bytes().expect("`path` is a string"))
                    .into_owned()
            })
            .collect();
        assert_eq!(paths, ["id", "name", "at"]);
        // `slots` releases the list when it drops, after the last read.
    }

    /// `rule:core-api/required-optional-and-nullable`'s first column at the row
    /// door: a column the result does not carry is an issue only where the
    /// field's constructor parameter declares no default, and a field that
    /// declares one is filled from the constant
    /// [`nvs_runtime::CodecField::default`] carries.
    ///
    /// Asked of one row in which **both** columns are absent, and asserted as a
    /// count: a hydration reading presence off the row alone reports two, and
    /// one reading it off the type — as a `?T` would — reports two as well,
    /// while either still looks right on whichever field is asked about on its
    /// own.
    #[test]
    fn an_absent_column_is_an_issue_only_where_the_parameter_declares_no_default() {
        use nvs_runtime::{CodecTy, FieldDefault};

        // Boxed for the sibling case's reason: a descriptor is identified by
        // its address, so the table never moves before the test ends.
        let mut table = Box::new(nvs_runtime::ClassTable::new());
        let id = table.define("Account", &["id", "name"], &[]);
        let mut defaulted = codec_field("name", 1, CodecTy::Str);
        defaulted.required = false;
        defaulted.default = Some(FieldDefault::Str("anon".to_owned()));
        table.set_db_codec(
            id,
            vec![codec_field("id", 0, CodecTy::Int), defaulted],
            2,
            vec![std::ptr::null(); 2],
        );
        let class = table.desc(id);

        let row = NvsArray::new();
        #[expect(
            unsafe_code,
            reason = "the boxed table lives to the end of the test, so the descriptor is live"
        )]
        let refused = unsafe {
            hydrate(&mut Ctx::new(OutputSink::Sink), class, &row)
                .expect_err("`id` declares no default, so its column cannot be missing")
        };

        let Fault::ThrownWithSlots(ThrownClass::Parse, message, slots) = refused else {
            panic!("a missing required column is a `ParseError` carrying `issues`")
        };
        assert!(
            message.contains("1 column(s) of `Account`"),
            "`name` filled and `id` did not: {message}"
        );
        let [(_, issues)] = *slots else {
            panic!("one slot, and it is `issues`")
        };
        let list = crate::arr::borrowed(issues.array_ptr().expect("`issues` is an `array<Issue>`"));
        assert_eq!(
            list.count(),
            1,
            "the absent defaulted column is filled rather than reported, and the \
             absent required one is reported rather than filled"
        );
        let issue = list.get_index(0).expect("the one issue");
        let object = issue.obj_ptr().expect("an issue is a shape value");
        let path = crate::instance::slot(object, 1);
        assert_eq!(
            path.as_str_bytes().expect("`path` is a string"),
            b"id",
            "the column named is the one with no default"
        );
        // `slots` releases the list when it drops, after the last read.
    }

    /// Stands in for the compiled `static fromRow(Db\Row $row): static` a class
    /// writes itself, with the ABI a compiled method has: slot 0 is the called
    /// class and slot 1 the row, and what it answers is read **out of the row**
    /// so that no path which failed to hand one over can produce it.
    ///
    /// It releases its parameter because a compiled Novis function does —
    /// [`nvs_runtime::call_static_on`] retained every slot before the jump —
    /// and retains what it hands back for the same reason.
    #[expect(
        unsafe_code,
        reason = "a method's slot array, its ownership convention and the out \
                  parameter are all `nvs_runtime::abi`'s calling convention, \
                  which a stand-in for a compiled member has to meet exactly"
    )]
    unsafe extern "C" fn from_row_stub(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let row = unsafe { *args.add(1) };
        let object = row
            .obj_ptr()
            .expect("`fromRow` is handed the `Core\\Db\\Row` every other reader gets");
        let columns = crate::arr::borrowed(
            crate::instance::slot(object, COLUMNS_AT)
                .array_ptr()
                .expect("a row's one slot holds its columns"),
        );
        let id = columns.get(b"id").expect("the row carries an `id` column");
        let id = unsafe { nvs_runtime::OwnedValue::retained(id) }.into_raw();
        let class = unsafe { *args }
            .as_class_desc()
            .expect("slot 0 is the called class");
        let account = unsafe { nvs_runtime::NvsObj::new(class) };
        account.set_field(0, id);
        unsafe { *out = Value::object(account) };
        unsafe { drop(nvs_runtime::OwnedValue::from_raw(row)) };
        nvs_runtime::OK
    }

    /// `rule:core-classes/derive-generates-what-is-missing`'s other door for a
    /// row: `Core\Db\Codec` declares `fromRow` alone, so a class that writes it
    /// carries no `#[Db\Derive]` — the two together are `E0757` — and records
    /// no column mapping at all.
    ///
    /// So the assertion is that an **empty** `db_codec` reaches the member the
    /// class wrote rather than the refusal it used to be, and that the member
    /// is handed the same `Core\Db\Row` a `query` would have answered with:
    /// the value that comes back is one only a call that received the row could
    /// have built. `rule:core-classes/db-column-types` admits the
    /// hand-written body beside the derived one, and `check_row_sites` lets the
    /// call site through for exactly this class.
    #[test]
    fn query_as_calls_a_hand_written_from_row() {
        let mut table = Box::new(nvs_runtime::ClassTable::new());
        let id = table.define("Account", &["id"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: FROM_ROW.into(),
                    code: from_row_stub as nvs_runtime::NvsFn as *const u8,
                    arity: 1,
                    // The call compares each argument with its tag, and a tag of `0`
                    // is a parameter of type `null`.
                    param_tags: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: true,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        let class = table.desc(id);

        let mut row = NvsArray::new();
        row.set(NvsStr::new(b"id"), Value::int(7));

        #[expect(
            unsafe_code,
            reason = "the boxed table lives to the end of the test, so the descriptor is live"
        )]
        let built = unsafe { hydrate(&mut Ctx::new(OutputSink::Sink), class, &row) }
            .expect("a class declaring `fromRow` hydrates through it");
        let account = built.obj_ptr().expect("`fromRow` returns an object");
        assert_eq!(
            crate::instance::slot(account, 0).as_int(),
            Some(7),
            "the member answered out of the row it was handed"
        );
        released(built);

        // The class that took neither door is still the backstop refusal, and
        // it now names both of them.
        let bare = table.define("Bare", &["id"], &[]);
        #[expect(
            unsafe_code,
            reason = "the boxed table lives to the end of the test, so the descriptor is live"
        )]
        let refused = unsafe { hydrate(&mut Ctx::new(OutputSink::Sink), table.desc(bare), &row) }
            .expect_err("no mapping and no `fromRow` is the program's own mistake");
        let Fault::Thrown(ThrownClass::Logic, message) = refused else {
            panic!("a class with neither half is a `LogicError`")
        };
        assert!(message.contains(FROM_ROW), "{message}");
        assert!(message.contains("E0806"), "{message}");
    }

    /// A result set over the rows given, with no class to hydrate into and no
    /// described columns — the three slots [`ROWS`] declares, in the order its
    /// readers name them.
    fn result_over(rows: [Value; 2]) -> Value {
        let mut held = NvsArray::new();
        for row in rows {
            held.append(row);
        }
        crate::instance::build(
            &ROWS,
            [
                Value::array(held),
                Value::null(),
                Value::array(NvsArray::new()),
            ],
        )
    }

    /// **`Core\Db\Rows::all` lends each row its own columns rather than copying
    /// them**, and takes every reference back when the caller drops the array.
    ///
    /// That is what [`ROWS_ALL_DOC`] means by one object each, and it is the
    /// half a `.nvst` cannot see: a member that copied would answer rows that
    /// compare equal under every comparison a program can write, while costing
    /// one array of the row's width per row — and a request rendering a result
    /// set calls this once for the whole set.
    ///
    /// The counts are asserted on both sides of the release, because a member
    /// that retained and never gave the references back reads exactly like
    /// this one until the answer is dropped. A second call closes it: a member
    /// that moved the arrays out of the result rather than lending them would
    /// leave the result empty and still pass everything above.
    // covers: Core\Db\Rows::all
    #[test]
    fn all_lends_every_row_its_own_columns_and_takes_the_references_back() {
        let mut ctx = Ctx::buffered();
        let mut north = NvsArray::new();
        north.set(NvsStr::new(b"label"), Value::text("north"));
        north.set(NvsStr::new(b"seats"), Value::int(4));
        let mut east = NvsArray::new();
        east.set(NvsStr::new(b"label"), Value::text("east"));
        east.set(NvsStr::new(b"seats"), Value::int(2));

        let rows = [Value::array(north), Value::array(east)];
        let held: Vec<_> = rows
            .iter()
            .map(|row| row.array_ptr().expect("a row is the array of its columns"))
            .collect();
        let result = result_over(rows);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds both rows, so they are \
                      live until it is released at the end"
        )]
        let before: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();

        let all = nvs_runtime::call(nvs_core_db_rows_all::HELPER, &mut ctx, &[result])
            .expect("a result set answers the rows it holds");
        let answered = crate::arr::borrowed(all.array_ptr().expect("`all` answers an `array<T>`"));
        assert_eq!(
            answered.count(),
            2,
            "one entry per row of the result and nothing else"
        );

        for (at, row) in held.iter().enumerate() {
            let object = answered
                .get_index(i64::try_from(at).expect("a two-row result fits an `i64`"))
                .expect("every entry is a row")
                .obj_ptr()
                .expect("a row is an object");
            assert_eq!(
                crate::instance::slot(object, COLUMNS_AT).array_ptr(),
                Some(*row),
                "`all` built a second copy of the columns the result already \
                 holds, at row {at}"
            );

            #[expect(
                unsafe_code,
                reason = "the result holds every row and this frame holds the \
                          answer, so both references are live here"
            )]
            let now = unsafe { NvsArray::refcount_of(*row) };
            assert_eq!(
                now,
                before[at] + 1,
                "the row objects outlive the call, so the member retained \
                 before it answered, and that second reference is what makes a \
                 caller's write separate a copy rather than reach into the \
                 result"
            );
        }

        released(all);

        for (at, row) in held.iter().enumerate() {
            #[expect(
                unsafe_code,
                reason = "the result is this frame's and is released below, so \
                          every row it holds is still live"
            )]
            let after = unsafe { NvsArray::refcount_of(*row) };
            assert_eq!(
                after, before[at],
                "dropping the array gives back exactly the one reference each \
                 row object took, so a request reading result sets neither \
                 leaks the rows nor frees one the result is still read from"
            );
        }

        let again = nvs_runtime::call(nvs_core_db_rows_all::HELPER, &mut ctx, &[result])
            .expect("the result still holds the rows it lent out");
        let twice = crate::arr::borrowed(again.array_ptr().expect("`all` answers an `array<T>`"));
        assert_eq!(
            twice.count(),
            2,
            "the result lost its rows by answering them once"
        );
        let object = twice
            .get_index(0)
            .expect("the first row")
            .obj_ptr()
            .expect("a row is an object");
        let columns = crate::arr::borrowed(
            crate::instance::slot(object, COLUMNS_AT)
                .array_ptr()
                .expect("a row's one slot holds its columns"),
        );
        assert_eq!(
            columns
                .get(b"label")
                .expect("the row carries the column it was built over")
                .as_str_bytes(),
            Some(b"north".as_slice()),
            "a second call answers the same rows, since there is no cursor the \
             first one moved past"
        );
        released(again);

        released(result);
    }

    /// **`Core\Db\Rows::column` answers a second reference to the value each
    /// row holds rather than a copy of it**, and frees what it has collected
    /// when a row does not carry the key.
    ///
    /// The first half is the member's cost: a column of sixteen-megabyte
    /// pictures read across a thousand rows is a thousand pointers, and a
    /// member copying instead would answer a list that compares equal under
    /// every comparison a program can write. The pointer is asserted first,
    /// then the count on both sides of the release.
    ///
    /// The second half is a refusal in the middle of the walk, which a program
    /// cannot reach: a real statement describes the same columns for every row,
    /// so only a result built here has a first row carrying the key and a
    /// second one without it. What the walk had already collected has to be
    /// freed by the throw, and the value it took its reference from is the one
    /// thing that says whether it was.
    // covers: Core\Db\Rows::column
    #[test]
    fn column_takes_one_reference_per_row_and_frees_what_it_collected_on_a_refusal() {
        let mut ctx = Ctx::buffered();
        let key = Value::text("label");
        let north = Value::text("north field");
        let text = north.str_ptr().expect("a label is a string");
        let mut first = NvsArray::new();
        first.set(NvsStr::new(b"label"), north);
        let mut second = NvsArray::new();
        second.set(NvsStr::new(b"label"), Value::text("east field"));
        let result = result_over([Value::array(first), Value::array(second)]);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds the row that holds this \
                      string, so it is live until the result is released"
        )]
        let before = unsafe { NvsStr::refcount_of(text) };

        let taken = nvs_runtime::call(nvs_core_db_rows_column::HELPER, &mut ctx, &[result, key])
            .expect("every row carries the column named");
        let list = crate::arr::borrowed(taken.array_ptr().expect("`column` answers an array"));
        assert_eq!(list.count(), 2, "one value per row and nothing else");
        assert_eq!(
            list.get_index(0).expect("the first row's value").str_ptr(),
            Some(text),
            "`column` copied the value the row already holds"
        );

        #[expect(
            unsafe_code,
            reason = "the row holds the string and this frame holds the list, \
                      so both references are live here"
        )]
        let held = unsafe { NvsStr::refcount_of(text) };
        assert_eq!(
            held,
            before + 1,
            "the list outlives the call, so the member retained before it \
             answered, and that is what makes a column of large values cost a \
             pointer per row"
        );

        released(taken);

        #[expect(
            unsafe_code,
            reason = "the result is this frame's and is released below, so the \
                      row it holds is still live"
        )]
        let after = unsafe { NvsStr::refcount_of(text) };
        assert_eq!(
            after, before,
            "dropping the list gives back exactly the one reference it took"
        );
        released(result);

        // The second row does not carry the key, so the walk refuses after it
        // has already taken a reference to the first row's value.
        let mut carries = NvsArray::new();
        let south = Value::text("south field");
        let collected = south.str_ptr().expect("a label is a string");
        carries.set(NvsStr::new(b"label"), south);
        let mut lacks = NvsArray::new();
        lacks.set(NvsStr::new(b"seats"), Value::int(4));
        let partial = result_over([Value::array(carries), Value::array(lacks)]);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds the row that holds this \
                      string, so it is live until the result is released"
        )]
        let taken_once = unsafe { NvsStr::refcount_of(collected) };

        let refused = nvs_runtime::call(nvs_core_db_rows_column::HELPER, &mut ctx, &[partial, key])
            .expect_err("a row that does not carry the key is a `LogicError`");
        assert_eq!(refused, nvs_runtime::THROWN, "the refusal is a throw");
        let message = ctx.take_pending().expect("a throw leaves its message");
        assert!(
            message.contains("no column is named"),
            "the refusal names the column the caller asked for: {message}"
        );

        #[expect(
            unsafe_code,
            reason = "the result is this frame's and is released below, so the \
                      row it holds is still live"
        )]
        let kept = unsafe { NvsStr::refcount_of(collected) };
        assert_eq!(
            kept, taken_once,
            "the throw freed the values the walk had already collected, so a \
             refused read leaks nothing"
        );

        released(partial);
        released(key);
    }

    /// **`Core\Db\Rows::columns` hands on the description the result already
    /// holds**, and every call answers that same array.
    ///
    /// That is what [`ROWS_COLUMNS_DOC`] means by the columns, and it is the
    /// half a `.nvst` cannot see: a member that copied the array, or that built
    /// its objects again per call, would answer a description agreeing with
    /// this one under every comparison a program can write — while costing one
    /// object per column every time, and a page printing the headings above a
    /// table calls this once per render.
    ///
    /// The pointer is asserted first, then the count on both sides of the
    /// release, since a member that retained and never gave the references back
    /// reads exactly like this one until the answers are dropped. A third call
    /// after those two closes it: a member that moved the array out of the
    /// result rather than lending it would answer nothing here and still pass
    /// everything above.
    // covers: Core\Db\Rows::columns
    #[test]
    fn columns_hand_on_the_one_description_the_result_holds() {
        let mut ctx = Ctx::buffered();
        let mut described = NvsArray::new();
        for label in ["seats", "label"] {
            described.append(crate::instance::build(
                &COLUMN,
                [Value::text(label), Value::int(0), Value::bool(true)],
            ));
        }
        let columns = Value::array(described);
        let held = columns
            .array_ptr()
            .expect("a description is the array of its columns");
        let result = crate::instance::build(
            &ROWS,
            [Value::array(NvsArray::new()), Value::null(), columns],
        );

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds the description, so it \
                      is live until the result is released at the end"
        )]
        let before = unsafe { NvsArray::refcount_of(held) };

        let first = nvs_runtime::call(nvs_core_db_rows_columns::HELPER, &mut ctx, &[result])
            .expect("`columns` reads one slot and has nothing to throw");
        let second = nvs_runtime::call(nvs_core_db_rows_columns::HELPER, &mut ctx, &[result])
            .expect("a second call reads the same slot");
        assert_eq!(
            first.array_ptr(),
            Some(held),
            "`columns` described the statement again instead of handing on what \
             the result holds"
        );
        assert_eq!(
            second.array_ptr(),
            Some(held),
            "two calls answer the same description rather than two descriptions \
             of the same statement"
        );

        #[expect(
            unsafe_code,
            reason = "the result holds the description and this frame holds both \
                      answers, so all three references are live here"
        )]
        let lent = unsafe { NvsArray::refcount_of(held) };
        assert_eq!(
            lent,
            before + 2,
            "each answer outlives its call, so the member retained once per \
             call, and that is what makes the description cost a pointer"
        );

        released(first);
        released(second);

        #[expect(
            unsafe_code,
            reason = "the result is this frame's and is released below, so the \
                      description it holds is still live"
        )]
        let after = unsafe { NvsArray::refcount_of(held) };
        assert_eq!(
            after, before,
            "dropping both answers gives back exactly the two references they \
             took"
        );

        let again = nvs_runtime::call(nvs_core_db_rows_columns::HELPER, &mut ctx, &[result])
            .expect("the description is still the result's own");
        assert_eq!(
            crate::arr::borrowed(again.array_ptr().expect("`columns` answers an array")).count(),
            2,
            "the member lends the description rather than moving it out of the \
             result"
        );
        released(again);
        released(result);
    }

    /// **`Core\Db\Rows::count` is the length of what the result already holds**,
    /// and reading it costs the result nothing.
    ///
    /// That is what [`ROWS_COUNT_DOC`] means by exact, and it is the half a
    /// `.nvst` cannot see: a member that walked the rows to count them, or that
    /// borrowed the array to do it, answers the same number on every result a
    /// program can build. The rows array's count is asserted on both sides of
    /// the call, so only a member reading the length answers here.
    ///
    /// The rest is what a result can be asked twice: the walk runs between the
    /// two reads, since a member that counted down as the rows were read would
    /// pass the first one alone, and a result over no rows closes it — an empty
    /// result is 0 rather than a refusal.
    // covers: Core\Db\Rows::count
    #[test]
    fn count_is_the_length_of_the_rows_and_the_result_keeps_it() {
        let mut ctx = Ctx::buffered();
        let mut north = NvsArray::new();
        north.set(NvsStr::new(b"seats"), Value::int(4));
        let mut east = NvsArray::new();
        east.set(NvsStr::new(b"seats"), Value::int(2));
        let mut carried = NvsArray::new();
        carried.append(Value::array(north));
        carried.append(Value::array(east));

        let rows = Value::array(carried);
        let held = rows
            .array_ptr()
            .expect("a result holds its rows as an array");
        let result =
            crate::instance::build(&ROWS, [rows, Value::null(), Value::array(NvsArray::new())]);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds the rows, so they are \
                      live until it is released below"
        )]
        let before = unsafe { NvsArray::refcount_of(held) };

        let counted = nvs_runtime::call(nvs_core_db_rows_count::HELPER, &mut ctx, &[result])
            .expect("`count` reads a length and has nothing to throw");
        assert_eq!(
            counted.as_uint(),
            Some(2),
            "`count` answered something other than the number of rows the \
             result holds"
        );

        #[expect(
            unsafe_code,
            reason = "the result still holds the rows here and is released below"
        )]
        let after = unsafe { NvsArray::refcount_of(held) };
        assert_eq!(
            after, before,
            "counting took no reference to the rows, which is what makes it a \
             length rather than a walk"
        );

        let walked = nvs_runtime::call(nvs_core_db_rows_all::HELPER, &mut ctx, &[result])
            .expect("the rows of a result read whole");
        released(walked);
        let again = nvs_runtime::call(nvs_core_db_rows_count::HELPER, &mut ctx, &[result])
            .expect("a counted result counts again");
        assert_eq!(
            again.as_uint(),
            Some(2),
            "reading the rows used the count up, so a program that counted \
             after it walked would answer one thing before and another after"
        );
        released(result);

        let empty = crate::instance::build(
            &ROWS,
            [
                Value::array(NvsArray::new()),
                Value::null(),
                Value::array(NvsArray::new()),
            ],
        );
        let none = nvs_runtime::call(nvs_core_db_rows_count::HELPER, &mut ctx, &[empty])
            .expect("a result that matched nothing is counted like any other");
        assert_eq!(
            none.as_uint(),
            Some(0),
            "a result over no rows answers 0, which is the answer a caller \
             branches on"
        );
        released(empty);
    }

    /// **`Core\Db\Rows::first` builds one row object over the row the result
    /// already holds**, and builds it again on every call because there is no
    /// cursor under it.
    ///
    /// That is what [`ROWS_FIRST_DOC`] means by the first row every time, and
    /// it is the half a `.nvst` cannot see: the row the object reads is lent,
    /// not copied, so a lookup by id over a row carrying a picture costs a
    /// pointer. The second row is asserted untouched beside it, since a member
    /// that built the whole result and answered its head reads exactly like
    /// this one from a program.
    ///
    /// The counts are taken on both sides of the release, and the empty result
    /// closes it: `null` is the answer rather than a throw, which is what makes
    /// the member safe to write in a condition.
    // covers: Core\Db\Rows::first
    #[test]
    fn first_lends_the_head_row_leaves_the_rest_alone_and_has_no_cursor() {
        let mut ctx = Ctx::buffered();
        let mut north = NvsArray::new();
        north.set(NvsStr::new(b"label"), Value::text("north"));
        let mut east = NvsArray::new();
        east.set(NvsStr::new(b"label"), Value::text("east"));

        let rows = [Value::array(north), Value::array(east)];
        let held: Vec<_> = rows
            .iter()
            .map(|row| row.array_ptr().expect("a row is the array of its columns"))
            .collect();
        let result = result_over(rows);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds both rows, so they are \
                      live until it is released at the end"
        )]
        let before: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();

        let head = nvs_runtime::call(nvs_core_db_rows_first::HELPER, &mut ctx, &[result])
            .expect("a result over two rows has a first one");
        let again = nvs_runtime::call(nvs_core_db_rows_first::HELPER, &mut ctx, &[result])
            .expect("a second call answers the first row again");

        #[expect(
            unsafe_code,
            reason = "the result holds both rows and this frame holds both \
                      answers, so every reference counted here is live"
        )]
        let lent: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();
        assert_eq!(
            lent[0],
            before[0] + 2,
            "each call lent the head row rather than copying it, which is what \
             makes a lookup over a wide row cost a pointer"
        );
        assert_eq!(
            lent[1], before[1],
            "the second row was touched, so the member read the whole result to \
             answer its head"
        );

        released(head);
        released(again);

        #[expect(
            unsafe_code,
            reason = "the result is this frame's and is released below, so the \
                      rows it holds are still live"
        )]
        let after: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();
        assert_eq!(
            after, before,
            "dropping both row objects gives back exactly the references they \
             took"
        );
        released(result);

        let empty = crate::instance::build(
            &ROWS,
            [
                Value::array(NvsArray::new()),
                Value::null(),
                Value::array(NvsArray::new()),
            ],
        );
        let none = nvs_runtime::call(nvs_core_db_rows_first::HELPER, &mut ctx, &[empty])
            .expect("an empty result is an answer rather than a failure");
        assert_eq!(
            none.tag_byte(),
            Value::null().tag_byte(),
            "a result that matched nothing answers `null`, which is what makes \
             the member safe to write in a condition"
        );
        released(empty);
    }

    /// **`Core\Db\Rows::value` answers the text the first row already holds
    /// rather than a copy of it**, and takes no reference to either row.
    ///
    /// The pointer is what decides it, because a member that copied would
    /// answer a text comparing equal on every line a program can write while
    /// spending the column's whole length per call — and a `select` of one
    /// value is what a request runs on its way to a page. The rows are counted
    /// on both sides for the other half: this member answers a column, so a
    /// row object is one allocation it never owes.
    ///
    /// The row carrying no columns is the half no `.nvst` reaches, because
    /// every statement an engine answers describes at least one column. It is
    /// the same `null` as the empty result below, which is what
    /// [`ROWS_VALUE_DOC`] means by the two not being told apart.
    // covers: Core\Db\Rows::value
    #[test]
    fn value_lends_the_head_columns_text_and_a_row_of_no_columns_reads_as_an_empty_result() {
        let mut ctx = Ctx::buffered();
        let stored = Value::text("Amélie");
        let mut north = NvsArray::new();
        north.set(NvsStr::new(b"label"), stored);
        north.set(NvsStr::new(b"seats"), Value::int(4));
        let mut east = NvsArray::new();
        east.set(NvsStr::new(b"label"), Value::text("east"));

        let text = stored
            .as_str_bytes()
            .map(<[u8]>::as_ptr)
            .expect("the first column was built holding a text");
        let rows = [Value::array(north), Value::array(east)];
        let held: Vec<_> = rows
            .iter()
            .map(|row| row.array_ptr().expect("a row is the array of its columns"))
            .collect();
        let result = result_over(rows);

        #[expect(
            unsafe_code,
            reason = "the result this frame built holds both rows, so they are \
                      live until it is released at the end"
        )]
        let before: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();

        // 1. Four reads of the one value, each answering the allocation the
        //    first row itself holds, and each of them the *first* column rather
        //    than the second the same row carries.
        for _ in 0..4 {
            let answered = nvs_runtime::call(nvs_core_db_rows_value::HELPER, &mut ctx, &[result])
                .expect("a result over two rows has a first value");
            assert_eq!(
                answered.as_str_bytes(),
                Some("Amélie".as_bytes()),
                "`value` answered something other than the first column of the \
                 first row"
            );
            assert_eq!(
                answered.as_str_bytes().map(<[u8]>::as_ptr),
                Some(text),
                "`value` built a second copy of the text the row already holds"
            );
            released(answered);
        }

        #[expect(
            unsafe_code,
            reason = "the result is this frame's and is released below, so the \
                      rows it holds are still live"
        )]
        let after: Vec<_> = held
            .iter()
            .map(|row| unsafe { NvsArray::refcount_of(*row) })
            .collect();
        assert_eq!(
            after, before,
            "reading a column took a reference to a row, so the member built a \
             row object it does not answer"
        );
        released(result);

        // 2. A result that matched nothing, and a row carrying no columns at
        //    all. Both are `null`, and the second is why the member declares
        //    `mixed` rather than putting the absence in a `?T`.
        let mut bare = NvsArray::new();
        bare.append(Value::array(NvsArray::new()));
        for rows in [NvsArray::new(), bare] {
            let empty = crate::instance::build(
                &ROWS,
                [
                    Value::array(rows),
                    Value::null(),
                    Value::array(NvsArray::new()),
                ],
            );
            let nothing = nvs_runtime::call(nvs_core_db_rows_value::HELPER, &mut ctx, &[empty])
                .expect("an absent value is an answer rather than a failure");
            assert_eq!(
                nothing.tag(),
                Some(Tag::Null),
                "a result with no value to answer threw instead of answering \
                 `null`, which is what a `select count(*)` would have to be \
                 wrapped in a `try` for"
            );
            released(empty);
        }
    }
}
