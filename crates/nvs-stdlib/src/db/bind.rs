//! From the values a program holds to the statement a driver runs, and from a
//! server's failure back to a class the program can catch.
//!
//! Everything here is the boundary's shape rather than any one driver's: a
//! parameter is a [`Bound`] whatever the wire will make of it, and a failure is
//! a [`nvs_db::DbErrorKind`] before it is a class name. That second ordering is
//! what lets five drivers disagree about error codes and still agree about
//! `rule:core-classes/db-error`'s kinds.

use super::*;

/// The request-table key and the `[db.<name>]` block behind a
/// `Core\Db\Connection` receiver.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not an object or whose handle slot
/// holds the wrong tag, on `Core\IO\File`'s reading of the identical pair: both
/// slots are written by [`nvs_core_db_connect`] and by nothing else, so either
/// is a paste error in this crate rather than anything a program can cause.
pub(super) fn connection_of(value: Value, member: &str) -> Result<(u64, Value), Fault> {
    let receiver = crate::instance::receiver(value, &CONNECTION, member)?;
    let key = crate::instance::slot(receiver, HANDLE_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{CONNECTION_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                CONNECTION.slots[HANDLE_AT]
            ))
        })?;
    Ok((key, crate::instance::slot(receiver, BLOCK_AT)))
}

/// The same pair off a [`TRANSACTION`], plus `rule:core-classes/db-transactions`'s first hazard.
///
/// The scope check is here rather than in each member because it is the
/// interface's rule and not any one member's: a `$tx` that escaped its
/// `runTransaction()` call still names a live connection, and running its
/// statement outside the transaction — silently, on whatever the connection is
/// doing now — is the failure that rule closes by name.
///
/// # Errors
///
/// A thrown `LogicError` for a transaction whose call has returned. A
/// [`Fault::fatal`] for a slot of the wrong tag, as [`connection_of`].
pub(super) fn transaction_of(value: Value, member: &str) -> Result<(u64, Value), Fault> {
    let receiver = crate::instance::receiver(value, &TRANSACTION, member)?;
    if crate::instance::slot(receiver, SCOPE_AT).as_bool() != Some(true) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!("{TRANSACTION_NAME}::{member}: transaction scope has ended"),
        ));
    }
    let key = crate::instance::slot(receiver, HANDLE_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{TRANSACTION_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                TRANSACTION.slots[HANDLE_AT]
            ))
        })?;
    Ok((key, crate::instance::slot(receiver, BLOCK_AT)))
}

/// The connection a `Core\Db\Queryable` member runs on, off **either** receiver
/// the interface has.
///
/// This is the whole of `rule:classes/no-traits`'s delegation at runtime. `Transaction
/// implements Queryable by $connection` gives the two classes one set of rows
/// under one set of symbols ([`TRANSACTION`] says why), so the helper behind a
/// row is handed whichever receiver the call site wrote and asks here which one
/// it got — rather than four forwarding bodies that would each be a second
/// place for the statement path to be written.
///
/// The order is deliberate: a [`TRANSACTION`] is asked about first because it
/// is the receiver carrying an extra rule, and [`connection_of`] is the
/// fallthrough that also produces the `Fault::fatal` for anything that is
/// neither.
pub(super) fn handle_of(value: Value, member: &str) -> Result<(u64, Value), Fault> {
    if crate::instance::is_instance(value, &TRANSACTION) {
        return transaction_of(value, member);
    }
    connection_of(value, member)
}

/// The `[db.<name>]` block a connection or a transaction was opened from, as the peer of its
/// `transaction` or `migration` event, and `None` for a connection with no block.
pub(super) fn peer_of(value: Value) -> Option<String> {
    let (_, block) = handle_of(value, "").ok()?;
    block.as_text().map(str::to_owned)
}

/// One element of `$params`, as both halves of the statement path need it: what
/// it does to the SQL text, and the values the bind reads out of it.
///
/// The two are one walk's answers and are carried together because the rewriter
/// is told the arity **before** anything is encoded — `rule:core-classes/db-parameters`'s expansion
/// changes the text, and the statement cache keys on the text it changed it
/// to, so an `inList`'s width has to be known a round trip early.
pub(super) struct Bound {
    /// The rewriter's view of this element: one marker, or an `inList`'s run of them.
    binding: nvs_db::Binding,
    /// What binds at those markers — one value, or the whole run in the array's
    /// own order. **Keys are not read**, which is `inList`'s own rule: a marker
    /// binds positions inside one placeholder and not names.
    ///
    /// Borrowed rather than retained, as every value read out of an argument in
    /// this crate is: the caller's `$params` array owns them and outlives the
    /// call.
    values: Vec<Value>,
}

/// One element of `$params`, read as either an ordinary value or `rule:core-classes/db-parameters`'s expansion marker.
pub(super) fn bound_of(value: Value) -> Bound {
    if !crate::instance::is_instance(value, &IN_LIST) {
        return Bound {
            binding: nvs_db::Binding::One,
            values: vec![value],
        };
    }
    // Its one slot is written by `nvs_core_db_in_list` and by nothing else, and
    // that member refuses an empty list — so this is an array, and the arity
    // below is at least one.
    let held = crate::instance::slot(
        value.obj_ptr().expect("an `InList` is an object"),
        VALUES_AT,
    );
    let values = held
        .array_ptr()
        .map(|array| {
            let list = crate::arr::borrowed(array);
            let mut held = Vec::with_capacity(list.count());
            let mut from = 0usize;
            while let Some(slot) = list.next_slot(from) {
                from = slot + 1;
                held.push(
                    list.value_at(slot)
                        .expect("next_slot only names live entries"),
                );
            }
            held
        })
        .unwrap_or_default();
    Bound {
        binding: nvs_db::Binding::List(values.len()),
        values,
    }
}

/// A statement path failure, worded by which half of it went wrong.
///
/// The three-way split is this crate's to make, because `nvs-db` sits below it
/// (`rule:core-classes/db-crate-boundary`), builds no fault at all and answers in
/// [`std::io::ErrorKind`]s instead. `InvalidInput` is every mistake **in the
/// call** — the rewriter's refusals, a value with no bound form, a second
/// statement on a streaming connection — so it is a `LogicError` the caller
/// fixes by writing the call differently. `Other` is the server's own refusal,
/// carrying its `SQLSTATE` and message. Everything left is the wire.
///
/// The middle one is `Core\Db\DbError` — `rule:core-classes/db-error`'s single class for every refusal the server made, sitting beside
/// `Core\Db\RolledBack` in the `Core\Error` tree so that a `catch` can tell a
/// refusal the program did not choose from one it did. Nothing about the
/// message changes with the class, and that rule requires it to carry no bound value.
///
/// The `Core\Db\DbError` it builds carries the normalised `kind`:
/// `nvs_db::ServerError::of(refused)` reads the driver's own classification
/// back out of the error this function is handed, and
/// [`Fault::thrown_with_slots`] writes it into
/// [`nvs_runtime::KIND_SLOT`] as the throw is recorded. A refusal the driver
/// answered with no [`nvs_db::ServerError`] behind it reads as `Other`, which
/// is what `Other` is for — the condition a code table does not
/// name — so the property is written on every path and never `null`.
///
/// **`sql` is the statement the caller wrote and not [`Statement::sql`]'s
/// rewrite of it**, and `None` for a member with no caller-written statement to
/// name. `rule:core-classes/db-error` lets the text ride the throw because it is developer-authored,
/// which the rewritten form is only at one remove: that form spells its markers
/// the way one driver wants them — `$1` here, `?` on MySQL — so carrying it
/// would make a property of a deliberately *normalised* error read differently
/// per driver, which is the thing the `kind` exists to stop. The `BEGIN`,
/// `COMMIT` and `SAVEPOINT` of `rule:core-classes/db-transactions` pass `None`
/// for the other half of the same reason:
/// that text is this runtime's, no program asked for it by name, and `?string`
/// already has an absent case that costs no slot.
///
/// **The server's own sentence never reaches `message`.** `{refused}` renders
/// [`nvs_db::ServerError`]'s `Display`, which holds no text the server chose,
/// and the sentence goes to `serverMessage` instead, a `?tainted string`
/// (`rule:core-classes/db-error`). It goes there only when `bound` is false: a
/// server may quote a bound value in its sentence, and a bound value may be
/// `secret`. A statement passes [`Statement::withholds_text`], which is false
/// when it bound nothing or its call site proved that no bound value is
/// `secret`. Where `bound` is true the slot stays `null`, and `message` says the
/// text was left out. A caller that cannot tell passes `true`, so the default
/// is closed. **What it spends:** one slot value on a statement whose text
/// rides, per thrown error.
pub(super) fn statement_failure(
    named: &str,
    block: &Value,
    sql: Option<&str>,
    bound: bool,
    refused: &std::io::Error,
) -> Fault {
    let name = block.as_text().unwrap_or("?");
    match refused.kind() {
        std::io::ErrorKind::InvalidInput => {
            Fault::thrown_as(ThrownClass::Logic, format!("{named}: {refused}"))
        }
        std::io::ErrorKind::Other => {
            let mut message = format!("{named}: `[db.{name}]` refused the statement: {refused}.");
            // Built once for both arms below: whether the driver classified the
            // refusal says nothing about whether there was a statement behind
            // it, so `sql` is not the server's half of the error and does not
            // follow the server's.
            let wrote = sql.map(|text| (nvs_runtime::SQL_SLOT, Value::text(text)));
            match nvs_db::ServerError::of(refused) {
                // The raw codes ride beside the kind normalised from them, so an
                // application that `DbError::Kind`'s eleven conditions do not cover reads
                // what the server actually said without the driver having to
                // widen that enum. `driverCode` joins the `SQLSTATE` only on a
                // backend that sends a vendor integer as well — MySQL does and
                // PostgreSQL does not, and `nvs_db::ServerError` owns why. It is
                // never the `SQLSTATE` again under a second name.
                //
                // And the `SQLSTATE` itself joins only where there is one:
                // `DbError` types it `?string` because TDS has no such field at all,
                // and an empty `sql_state` is how that driver says so — the
                // field's own doc owns the reading. Writing it anyway would put
                // `""` where a program tests for `null`. A state that is not
                // five letters or digits is left out too, because the property
                // is a plain `string` and the server picks the bytes.
                Some(server) => {
                    let mut slots = vec![(nvs_runtime::KIND_SLOT, error_kind_value(server.kind))];
                    if let Some(state) = server.sql_state_shown() {
                        slots.push((nvs_runtime::SQL_STATE_SLOT, Value::text(state)));
                    }
                    if let Some(code) = server.driver_code {
                        slots.push((nvs_runtime::DRIVER_CODE_SLOT, Value::int(i64::from(code))));
                    }
                    // `constraint` joins them only where the condition named
                    // one, which most conditions do not. An unwritten slot
                    // already reads `null`, so the absent case costs no value
                    // here and no branch in the program that reads it — the
                    // same reason `driverCode` above is written only where a
                    // server sends one.
                    if let Some(constraint) = &server.constraint {
                        slots.push((nvs_runtime::CONSTRAINT_SLOT, Value::text(constraint)));
                    }
                    if bound {
                        message.push_str(
                            " The server's message is not shown because the statement may have \
                             bound a `secret` value.",
                        );
                    } else {
                        slots.push((
                            nvs_runtime::SERVER_MESSAGE_SLOT,
                            Value::text(&server.message),
                        ));
                    }
                    slots.extend(wrote);
                    #[expect(
                        unsafe_code,
                        reason = "each value was made above for its slot with the type \
                                  `DbError` declares there, and `kind`, the one slot that \
                                  is not `?T`, is always among them"
                    )]
                    unsafe {
                        Fault::thrown_with_slots(ThrownClass::DbError, message, slots)
                    }
                }
                None => {
                    let mut slots = vec![(
                        nvs_runtime::KIND_SLOT,
                        error_kind_value(nvs_db::DbErrorKind::Other),
                    )];
                    slots.extend(wrote);
                    #[expect(
                        unsafe_code,
                        reason = "a fresh `DbError::Kind` for `kind`, the one slot that is not \
                                  `?T`, and a fresh string for `sql`"
                    )]
                    unsafe {
                        Fault::thrown_with_slots(ThrownClass::DbError, message, slots)
                    }
                }
            }
        }
        _ => Fault::thrown_as(
            ThrownClass::Io,
            format!("{named}: `[db.{name}]` failed while the statement was running: {refused}"),
        ),
    }
}

/// A [`nvs_db::DbErrorKind`] as the [`ERROR_KIND`] case a program matches on,
/// which at runtime is that case's ordinal under the enum tag
/// (`rule:enums/closed-integer-type`, `rule:enums/representation`) — so a
/// `match ($e->kind) { Core\Db\DbError::Kind::Deadlock => … }` reads what the
/// server itself said.
///
/// [`column_type_value`]'s rule, for its reason: the ordinal is looked up
/// rather than written a second time, and what is spelled here is only the
/// *name* correspondence neither half of the enum knows.
/// `every_db_error_kind_case_is_named` holds it total in both directions, which
/// is also what makes the `expect` unreachable.
pub(crate) fn error_kind_value(of: nvs_db::DbErrorKind) -> Value {
    let case = error_kind_case(of);
    let (_, ordinal) = ERROR_KIND
        .cases
        .iter()
        .find(|(name, _)| *name == case)
        .expect("every `nvs_db::DbErrorKind` names a case `ERROR_KIND` registers");
    Value::enum_int(*ordinal)
}

/// The [`nvs_db::DbErrorKind`] a `Core\Db\DbError::Kind` value is, or `None` for
/// anything that is not one of its ordinals — [`error_kind_value`] read
/// backwards, which is how `rule:core-classes/db-transactions`'s retry asks what a *thrown* `Db\DbError`
/// carries when there is no [`nvs_db::ServerError`] left to ask.
///
/// Inverted through the forward function rather than written as a second
/// `match`: the name correspondence exists once, in [`error_kind_case`], and a
/// table spelled out again here would be free to disagree with it. The scan is
/// over eleven entries on a failure path.
pub(super) fn error_kind_of(value: Value) -> Option<nvs_db::DbErrorKind> {
    let ordinal = value.as_int()?;
    EVERY_ERROR_KIND
        .into_iter()
        .find(|kind| error_kind_value(*kind).as_int() == Some(ordinal))
}

/// Every [`nvs_db::DbErrorKind`], in [`ERROR_KIND`]'s own order.
///
/// Written out because that enum carries no roster of its own, and guarded
/// rather than trusted: `every_db_error_kind_case_is_named` maps this list
/// through [`error_kind_case`] and compares it against the registered cases,
/// so a variant left out here is a case name with nothing producing it.
pub(super) const EVERY_ERROR_KIND: [nvs_db::DbErrorKind; 11] = [
    nvs_db::DbErrorKind::UniqueViolation,
    nvs_db::DbErrorKind::ForeignKeyViolation,
    nvs_db::DbErrorKind::NotNullViolation,
    nvs_db::DbErrorKind::CheckViolation,
    nvs_db::DbErrorKind::Deadlock,
    nvs_db::DbErrorKind::SerializationFailure,
    nvs_db::DbErrorKind::ConnectionLost,
    nvs_db::DbErrorKind::Timeout,
    nvs_db::DbErrorKind::Syntax,
    nvs_db::DbErrorKind::Permission,
    nvs_db::DbErrorKind::Other,
];

/// The [`ERROR_KIND`] case one [`nvs_db::DbErrorKind`] is, by name.
///
/// Exhaustive on purpose — a variant added over there arrives here as a
/// non-exhaustive `match` rather than as a refusal that classifies wrongly.
pub(super) fn error_kind_case(of: nvs_db::DbErrorKind) -> &'static str {
    match of {
        nvs_db::DbErrorKind::UniqueViolation => "UniqueViolation",
        nvs_db::DbErrorKind::ForeignKeyViolation => "ForeignKeyViolation",
        nvs_db::DbErrorKind::NotNullViolation => "NotNullViolation",
        nvs_db::DbErrorKind::CheckViolation => "CheckViolation",
        nvs_db::DbErrorKind::Deadlock => "Deadlock",
        nvs_db::DbErrorKind::SerializationFailure => "SerializationFailure",
        nvs_db::DbErrorKind::ConnectionLost => "ConnectionLost",
        nvs_db::DbErrorKind::Timeout => "Timeout",
        nvs_db::DbErrorKind::Syntax => "Syntax",
        nvs_db::DbErrorKind::Permission => "Permission",
        nvs_db::DbErrorKind::Other => "Other",
    }
}

/// The refusal for a column of one of `rule:core-classes/db-column-types`'s five class-typed rows
/// holding a value the `Core\Time` type it maps to has no representation for.
///
/// That rule's own: a structured column that does not parse throws rather than
/// reading back as something else. Three values reach it in
/// practice — PostgreSQL's `TIME` of `24:00:00`, which is a reading
/// `Core\Time\TimeOfDay` deliberately does not have, MySQL's zero date
/// `0000-00-00`, which its own driver hands over unchecked because the calendar
/// is over here ([`nvs_db::MySqlDate`]), and a year outside the calendar
/// `Core\Time`'s types count. `crate::time`'s seams own every one of those
/// bounds and answer `None`; naming the column is this side's half, since that
/// is what the program's next act needs.
pub(super) fn unrepresentable_column(named: &str, column: &str, row: &str) -> Fault {
    Fault::thrown(format!(
        "{named}: the column `{column}` holds a {row} that no `Core\\Time` type has a value for \
         — PostgreSQL's `24:00:00`, MySQL's zero date and a year outside the calendar \
         `Core\\Time\\Date` counts are the three — and a cast to text in the statement reads one \
         back as the server rendered it",
        column = nvs_runtime::quoted(column)
    ))
}

/// A statement the wire is ready for: which connection it goes to, the
/// rewritten text of `rule:core-classes/db-parameters`, and its values encoded in the order that text asks for them.
///
/// The two members that send one differ **only in what they do with the
/// answer**. `rule:core-classes/db-statement-members` gives `query` and `execute` one signature and one
/// binding rule, so everything up to the send is [`statement_of`] and the
/// members are the two ways of reading a stream that has already started —
/// which is also why a write's values are checked exactly as a read's are, with
/// no second path for a caller to find a difference in.
pub(super) struct Statement {
    /// The key its connection is filed under in the request's own table.
    pub(super) key: u64,
    /// The `[db.<name>]` block it was opened by, so a refusal can name the
    /// connection without holding it.
    pub(super) block: Value,
    /// The rewritten text, in the driver's own placeholder spelling. A
    /// refusal names the caller's own spelling instead — [`statement_failure`]'s
    /// `sql` parameter — because this one is a property of the driver.
    pub(super) sql: String,
    /// One entry per marker that text holds, in the **statement's** order and
    /// never the array's.
    pub(super) binds: Binds,
    /// Whether the call site proved that no bound value is `secret`: the
    /// [`crate::registry::QUERY_SITE_PLAIN_BINDS`] bit of its site word, set by
    /// [`Statement::at`]. `false` until then, so the default is closed.
    pub(super) plain_binds: bool,
}

impl Statement {
    /// The same statement, for the call whose site word is `site`: the last
    /// argument of a `crate::registry::QUERY_SITE_MEMBERS` member. Only the
    /// [`crate::registry::QUERY_SITE_PLAIN_BINDS`] bit is read here.
    #[must_use]
    pub(super) fn at(mut self, site: Value) -> Statement {
        self.plain_binds = plain_binds(site);
        self
    }

    /// Whether an error from this statement leaves the server's text out:
    /// it bound a value, and its call site did not prove every bound value
    /// plain. [`statement_failure`]'s `bound`.
    pub(super) fn withholds_text(&self) -> bool {
        self.binds.bound() && !self.plain_binds
    }
}

/// Whether the site word `site` carries
/// [`crate::registry::QUERY_SITE_PLAIN_BINDS`]. The zero word a callable
/// reference passes does not, nor does a word that is not an integer.
pub(super) fn plain_binds(site: Value) -> bool {
    site.as_int()
        .is_some_and(|word| word & crate::registry::QUERY_SITE_PLAIN_BINDS != 0)
}

/// One statement's bound values, in whichever form its driver takes them.
///
/// [`Encoder`]'s split, one step later: the four drivers with a wire read a
/// parameter as octets, and SQLite takes a [`nvs_db::SqliteValue`] by value —
/// `nvs_db::sqlite`'s module doc owns why that one is owned rather than
/// borrowed.
///
/// **One tag for the whole vector and not one per element**, because what it
/// says is a property of the *statement*: every bind of one statement is its own
/// connection's driver's, [`rendering_of`] having read that driver off the
/// connection the send then matches on. A per-element tag would cost a
/// discriminant per parameter and would be able to describe a mixture nothing
/// can send.
pub(super) enum Binds {
    /// PostgreSQL, MySQL, MariaDB and SQL Server: `None` where the bound value
    /// is `null`, which is how all four spell it on the wire.
    Wire(Vec<Option<Vec<u8>>>),
    /// SQLite: one storage class per marker, `SqliteValue::Null` among them.
    /// [`Self::sqlite`] built it.
    Sqlite {
        /// The values, until [`Self::take_sqlite`] moves them to the driver.
        values: std::cell::Cell<Vec<nvs_db::SqliteValue>>,
        /// Whether there was any value, which is still read after the move.
        bound: bool,
    },
}

impl Binds {
    /// The binds of a SQLite statement.
    pub(super) fn sqlite(values: Vec<nvs_db::SqliteValue>) -> Self {
        Binds::Sqlite {
            bound: !values.is_empty(),
            values: std::cell::Cell::new(values),
        }
    }

    /// The wire drivers' view: one borrowed slice per marker.
    ///
    /// Empty for a SQLite statement, which no caller reads rather than a wrong
    /// answer any caller could act on: the four arms that take this are reached
    /// by matching the same connection [`rendering_of`] chose the encoder off,
    /// so a statement bound one way and sent the other is a bug in this file and
    /// not a state a program can reach.
    pub(super) fn wire(&self) -> Vec<Option<&[u8]>> {
        match self {
            Binds::Wire(rendered) => rendered.iter().map(|one| one.as_deref()).collect(),
            Binds::Sqlite { .. } => Vec::new(),
        }
    }

    /// The bytes that a batch of `sets` allocates to send them: a list of the
    /// sets' views and one of its slices, or SQLite's list of moved sets, and
    /// one borrowed slice per value. **Cost:** one addition per set.
    pub(super) fn views_len(sets: &[Self]) -> usize {
        const PER_SET: usize = 2 * size_of::<Vec<Option<&[u8]>>>() + size_of::<&[Option<&[u8]>]>();
        sets.iter().fold(0usize, |bytes, set| {
            let values = match set {
                Binds::Wire(rendered) => rendered.len(),
                Binds::Sqlite { .. } => 0,
            };
            bytes
                .saturating_add(PER_SET)
                .saturating_add(values.saturating_mul(size_of::<Option<&[u8]>>()))
        })
    }

    /// SQLite's values, moved out, because `nvs_db::SqliteConn::query` takes its
    /// parameters owned. A statement is sent once, so nothing reads them after
    /// this, and a value of several megabytes is not copied a second time.
    pub(super) fn take_sqlite(&self) -> Vec<nvs_db::SqliteValue> {
        match self {
            Binds::Sqlite { values, .. } => values.take(),
            Binds::Wire(_) => Vec::new(),
        }
    }

    /// Whether the statement bound any value — [`statement_failure`]'s
    /// `bound`, which keeps the server's text off the error when it is true. It
    /// is the same before and after [`Self::take_sqlite`].
    pub(super) fn bound(&self) -> bool {
        match self {
            Binds::Wire(rendered) => !rendered.is_empty(),
            Binds::Sqlite { bound, .. } => *bound,
        }
    }
}

/// The bytes that one entry of `$params` takes in [`statement_in`] besides its
/// name and its values: its [`Bound`], and its places in the two lists that the
/// rewrite and the encoding read.
const PARAM_ROOM: usize =
    size_of::<(String, Bound)>() + size_of::<(&str, nvs_db::Binding)>() + size_of::<&Bound>();

/// The longest text of a `float`: Rust writes `5e-324` with every zero, and a
/// denormal has up to 17 digits after them.
const LONGEST_FLOAT: usize = 344;

/// The bytes that a value with a short text takes: a number, a `decimal` or an
/// `Instant`.
const SHORT_VALUE: usize = 48;

/// Asks the request's memory limit for what the rewrite of `sql` allocates:
/// the new text, [`PARAM_ROOM`] per entry of `params`, and one borrowed value
/// per element of an `inList`. A name in `params` is copied, so its length
/// counts.
///
/// [`nvs_db::rewrite`] asks for the markers itself, and [`afford_values`] for
/// the driver's copies of the values.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s.
fn afford_markers(sql: &str, params: &NvsArray, named: &str) -> Result<(), Fault> {
    let mut bytes = sql.len();
    let mut from = 0usize;
    while let Some(slot) = params.next_slot(from) {
        from = slot + 1;
        let markers = params.value_at(slot).map_or(1, marker_count);
        bytes = bytes
            .saturating_add(PARAM_ROOM)
            .saturating_add(markers.saturating_mul(size_of::<Value>()));
        if let Some(nvs_runtime::SlotKey::Str(name)) = params.slot_key(slot) {
            bytes = bytes.saturating_add(name.as_bytes().len());
        }
    }
    nvs_runtime::affordable(Some(bytes), named).map(drop)
}

/// How many markers `value` binds: the length of an `inList`, and one for
/// every other value.
fn marker_count(value: Value) -> usize {
    if !crate::instance::is_instance(value, &IN_LIST) {
        return 1;
    }
    value
        .obj_ptr()
        .and_then(|list| crate::instance::slot(list, VALUES_AT).array_ptr())
        .map_or(1, |array| crate::arr::borrowed(array).count())
}

/// Asks the request's memory limit for the driver's copies of `values`, one per
/// marker of the statement.
///
/// The encoders of `nvs_db` copy each value and never ask, so all of the copies
/// are asked here before the first one. **Cost:** one addition per marker.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s.
fn afford_values(
    dialect: nvs_db::Dialect,
    values: impl Iterator<Item = Value>,
    named: &str,
) -> Result<(), Fault> {
    let bytes = values.fold(0usize, |bytes, value| {
        bytes
            .saturating_add(size_of::<nvs_db::SqliteValue>())
            .saturating_add(encoded_len(dialect, value))
    });
    nvs_runtime::affordable(Some(bytes), named).map(drop)
}

/// The most bytes that the encoder of `dialect` allocates for `value`.
fn encoded_len(dialect: nvs_db::Dialect, value: Value) -> usize {
    match value.tag() {
        Some(Tag::Str) => value.as_str_bytes().map_or(0, <[u8]>::len),
        Some(Tag::Bytes) => {
            let length = value.as_bytes().map_or(0, <[u8]>::len);
            match dialect {
                // Two hexadecimal digits per byte, after `\x`.
                nvs_db::Dialect::PostgreSql => length.saturating_mul(2).saturating_add(2),
                // The mark in front of the bytes.
                nvs_db::Dialect::SqlServer => length.saturating_add(1),
                nvs_db::Dialect::MySql | nvs_db::Dialect::Sqlite => length,
            }
        }
        Some(Tag::Float) => match value.as_float().unwrap_or_default().abs() {
            0.0 | 1e-20..1e20 => SHORT_VALUE,
            _ => LONGEST_FLOAT,
        },
        Some(Tag::Null | Tag::Bool) => 0,
        _ => SHORT_VALUE,
    }
}

/// Everything `rule:core-classes/db-statement-members` and `rule:core-classes/db-parameters` do to a call before it reaches the socket:
/// the `$params` keying rule, the rewrite, and the encoding.
///
/// **Both halves are the receiver's own driver's**, which is the one thing a
/// caller cannot state: [`rendering_of`] reads it off the connection filed
/// under the receiver's key, and the placeholder rewrite and the value encoding follow it
/// together. The context is borrowed for that lookup alone and released before
/// the caller reaches [`transacting`], so a member still binds and sends inside
/// one borrow each.
///
/// Both spellings of the member's name are passed because two things want
/// different ones: `member` is the bare name [`connection_of`] builds
/// `Class::member` out of, and `named` is the whole spelling the messages here
/// already hold a class in. The argument slots are read the same way for each
/// member, since both take the identical two parameters.
///
/// # Errors
///
/// [`rendering_of`]'s throw for a driver with no statement path yet, a thrown
/// `LogicError` for a `$params` keyed both ways at once, and whatever
/// [`statement_failure`] makes of the rewriter's and the encoder's refusals. A
/// [`Fault::fatal`] for a statement whose copies do not fit in the request's
/// memory limit, and for an argument of the wrong tag, which the registry row
/// refuses first.
pub(super) fn statement_of(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    member: &str,
    named: &str,
) -> Result<Statement, Fault> {
    let (key, block) = handle_of(args[0], member)?;
    let (dialect, encode, zone) = rendering_of(ctx, key, &block, named)?;
    statement_in(dialect, encode, zone, key, block, args, named)
}

/// [`statement_of`] with the connection already asked about, so a batch asks
/// once for every set it binds rather than once per set.
///
/// `zone` is the connection's declared zone in seconds east of UTC, and a
/// `Core\Time\Instant` binds only where it is `0` ([`instant_micros`]).
///
/// The key and the block are passed in for that reason and not carried back out
/// of [`handle_of`] again: they are the receiver's, and every set of a batch has
/// the same one.
///
/// # Errors
///
/// [`statement_of`]'s, less the lookup it has already done.
pub(super) fn statement_in(
    dialect: nvs_db::Dialect,
    encode: Encoder,
    zone: i32,
    key: u64,
    block: Value,
    args: &[Value],
    named: &str,
) -> Result<Statement, Fault> {
    // Unreachable from source: parameter 0 is a `string` in `CONNECTION`
    // above, so a non-text argument is refused at `E0401` first — the same
    // judgement `Core\Db::quoteIdentifier`'s guard states.
    let sql = args[1].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{named} expected a `string` statement, got tag {}",
            args[1].tag_byte()
        ))
    })?;
    // Unreachable for that reason too: the row declares `array<mixed>`.
    let params = args[2].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{named} expected {:?} for its parameters, got tag {}",
            Tag::Array,
            args[2].tag_byte()
        ))
    })?;

    // A `$params` array is list-keyed for `?` and string-keyed for `:name`,
    // and an array that mixes the two throws.
    // The refusal is here rather than in the rewriter because an array is
    // the only thing that can be both, and the rewriter is handed one form.
    let held = crate::arr::borrowed(params);
    afford_markers(sql, &held, named)?;
    let mut positional: Vec<Bound> = Vec::new();
    let mut keys: Vec<(String, Bound)> = Vec::new();
    let mut from = 0usize;
    while let Some(slot) = held.next_slot(from) {
        from = slot + 1;
        let value = held
            .value_at(slot)
            .expect("next_slot only names live entries");
        let bound = bound_of(value);
        match held
            .slot_key(slot)
            .expect("next_slot only names live entries")
        {
            nvs_runtime::SlotKey::Index(_) if keys.is_empty() => {
                if positional.is_empty() {
                    positional.reserve_exact(held.count());
                }
                positional.push(bound);
            }
            nvs_runtime::SlotKey::Str(name) if positional.is_empty() => {
                if keys.is_empty() {
                    keys.reserve_exact(held.count());
                }
                // A key is a Novis `string` and so is UTF-8 by `rule:types/bytes`;
                // the lossy read is the spelling that needs no unreachable
                // arm to say so.
                keys.push((String::from_utf8_lossy(name.as_bytes()).into_owned(), bound));
            }
            _ => {
                return Err(Fault::thrown_as(
                    ThrownClass::Logic,
                    format!(
                        "{named}: `$params` is keyed both ways at once, and a statement is \
                         written one way or the other — a list-keyed array binds `?` in \
                         order, a string-keyed one binds `:name`"
                    ),
                ));
            }
        }
    }

    let arities: Vec<nvs_db::Binding> = positional.iter().map(|bound| bound.binding).collect();
    let keyed: Vec<(&str, nvs_db::Binding)> = keys
        .iter()
        .map(|(name, bound)| (name.as_str(), bound.binding))
        .collect();
    let spelling = if keys.is_empty() {
        nvs_db::Params::Positional(&arities)
    } else {
        nvs_db::Params::Named(&keyed)
    };
    let any_bound = !positional.is_empty() || !keys.is_empty();
    let rewritten = nvs_db::rewrite(sql, spelling, dialect)
        .map_err(|refused| statement_failure(named, &block, Some(sql), any_bound, &refused))?;

    let bounds: Vec<&Bound> = if keys.is_empty() {
        positional.iter().collect()
    } else {
        keys.iter().map(|(_, bound)| bound).collect()
    };
    let marked = rewritten.binds.iter();
    let marked = marked.map(|source| bounds[source.arg].values[source.element]);
    afford_values(dialect, marked, named)?;
    // A loop per shape rather than one loop with a `match` inside it: the rule
    // is identical and only the vector's type is not, and the refusal a value
    // draws is [`statement_failure`]'s on either side.
    let refused = |why: std::io::Error| statement_failure(named, &block, Some(sql), true, &why);
    let binds = match encode {
        Encoder::Wire(encode, instant) => {
            let mut rendered: Vec<Option<Vec<u8>>> = Vec::with_capacity(rewritten.binds.len());
            for source in &rewritten.binds {
                let value = bounds[source.arg].values[source.element];
                let one = match instant_micros(value, zone, &block) {
                    Some(micros) => micros.and_then(instant),
                    None => encode(value),
                };
                rendered.push(one.map_err(refused)?);
            }
            Binds::Wire(rendered)
        }
        Encoder::Sqlite(encode, instant) => {
            let mut rendered: Vec<nvs_db::SqliteValue> = Vec::with_capacity(rewritten.binds.len());
            for source in &rewritten.binds {
                let value = bounds[source.arg].values[source.element];
                let one = match instant_micros(value, zone, &block) {
                    Some(micros) => micros.and_then(instant),
                    None => encode(value),
                };
                rendered.push(one.map_err(refused)?);
            }
            Binds::sqlite(rendered)
        }
    };

    Ok(Statement {
        key,
        block,
        sql: rewritten.sql,
        binds,
        plain_binds: false,
    })
}

/// The microseconds since the Unix epoch of `value`, where it is a
/// `Core\Time\Instant`, and `None` for every other value.
///
/// The count is the floor: nanoseconds below a microsecond are dropped, and a
/// moment before the epoch rounds down, never toward zero. The driver turns it
/// into the UTC text its server reads (`rule:core-classes/db-parameters`).
///
/// **The bind needs a UTC connection.** MySQL's `DATETIME` and a zone-less
/// column on every backend store the civil time with no offset. On a
/// connection whose `time_zone` is not UTC, that civil time would read back as
/// another moment. So a non-zero `zone` is an `InvalidInput` naming the block
/// and its zone, which [`statement_failure`] throws as a `LogicError` before
/// anything is sent. **Cost:** one class check per bound value, and no
/// allocation beyond the encoded text.
fn instant_micros(value: Value, zone: i32, block: &Value) -> Option<std::io::Result<i64>> {
    if !crate::instance::is_instance(value, &crate::time::INSTANT) {
        return None;
    }
    if zone != 0 {
        return Some(Err(not_utc(block.as_text().unwrap_or("?"), zone)));
    }
    let at = crate::time::instant_of(&[value], 0, "bind").ok()?;
    let nanos = i128::from(at.as_second()) * 1_000_000_000 + i128::from(at.subsec_nanosecond());
    // Every `Instant` is within the years -9999 to 9999, about 3.2e17
    // microseconds from the epoch, so the count always fits.
    Some(Ok(
        i64::try_from(nanos.div_euclid(1_000)).unwrap_or(i64::MAX)
    ))
}

/// The refusal for an `Instant` bound on a connection whose declared zone is
/// `zone` seconds east of UTC, naming the block it was opened from.
fn not_utc(block: &str, zone: i32) -> std::io::Error {
    let sign = if zone < 0 { '-' } else { '+' };
    let magnitude = zone.unsigned_abs();
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!(
            "a `Core\\Time\\Instant` cannot be bound on `[db.{block}]`, because its `time_zone` \
             is `{sign}{:02}:{:02}`. An `Instant` is stored in UTC. Set `time_zone = \"UTC\"` in \
             `[db.{block}]`",
            magnitude / 3_600,
            magnitude / 60 % 60
        ),
    )
}

/// `rule:core-classes/db-statement-members`'s batch: one statement the wire is ready for, and one encoded
/// set of values per execution it is about to get.
///
/// It is deliberately not a `Vec<Statement>`. Every set rewrites to the *same*
/// text or the batch is refused, so the text is held once here — which is also
/// the invariant, written into the shape rather than left as a rule
/// [`batch_of`] has to be trusted to have checked.
pub(super) struct Batch {
    /// The key its connection is filed under in the request's own table.
    pub(super) key: u64,
    /// The `[db.<name>]` block it was opened by, so a refusal can name the
    /// connection without holding it.
    pub(super) block: Value,
    /// The rewritten text, which every set agreed on — or, for an empty
    /// `$sets`, the caller's own text unrewritten, which never reaches the wire
    /// because [`nvs_db::PgConn::execute_many`] answers `0` before it prepares
    /// anything.
    pub(super) sql: String,
    /// One encoded set per execution, each in the **statement's** order, as
    /// [`Statement::binds`] is — and each in its driver's own shape, since every
    /// set of one batch went through the one [`Encoder`] its connection chose.
    pub(super) binds: Vec<Binds>,
}

/// `executeMany`'s `$sets`, read as one [`statement_of`] per set with the
/// expansions checked to agree.
///
/// **Each set is a whole `$params`**, so it gains the keying rule, the
/// rewrite and the encoding from the member that already owns them — a set
/// cannot be bound by a weaker rule than the one `execute` would have applied
/// to it on its own.
///
/// **The sets must rewrite to one text, and that is a stronger check than the
/// arity one it looks like.** `rule:core-classes/db-one-api`'s statement cache is
/// keyed on the SQL *plus its expansion arity* and `rule:core-classes/db-parameters`
/// expands an `inList` into as many markers as it has
/// elements, so two sets whose `inList`s differ in width are two prepared
/// statements — the driver's own `execute_many` refuses them on the count, and
/// this refuses them on the text, which is the thing the count stands for and
/// can name in the message.
///
/// Each set reads the request's deadline once, which costs one load, because
/// each one rewrites the whole statement.
///
/// # Errors
///
/// A `FATAL` once the deadline has passed, and a thrown `LogicError` for two
/// sets that do not rewrite alike, plus whatever
/// [`statement_in`] throws for any one of them and [`rendering_of`]'s throw for
/// a driver with no statement path yet. A [`Fault::fatal`] for an argument of
/// the wrong tag, which the registry row refuses first.
pub(super) fn batch_of(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    member: &str,
    named: &str,
) -> Result<Batch, Fault> {
    let (key, block) = handle_of(args[0], member)?;
    // Once for the batch: every set binds to the same connection, so asking per
    // set would be the same answer read `$sets` times.
    let (dialect, encode, zone) = rendering_of(ctx, key, &block, named)?;
    // Unreachable from source for both, as in `statement_of`: the row declares
    // a `string` and an `array<array<mixed>>`, so `E0401` refuses either tag
    // first.
    let sql = args[1].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{named} expected a `string` statement, got tag {}",
            args[1].tag_byte()
        ))
    })?;
    let given = args[2].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{named} expected {:?} for its parameter sets, got tag {}",
            Tag::Array,
            args[2].tag_byte()
        ))
    })?;

    let held = crate::arr::borrowed(given);
    let mut text: Option<String> = None;
    // One entry per set, also for a set with no value, which costs the program 16 bytes.
    nvs_runtime::affordable(held.count().checked_mul(size_of::<Binds>()), named)?;
    let mut binds: Vec<Binds> = Vec::with_capacity(held.count());
    let mut from = 0usize;
    while let Some(slot) = held.next_slot(from) {
        from = slot + 1;
        nvs_runtime::poll_deadline(ctx, named)?;
        let set = held
            .value_at(slot)
            .expect("next_slot only names live entries");
        let at = binds.len();
        // The inner type's turn to be unreachable: the element is an
        // `array<mixed>` by the row, and `statement_of` would call a non-array
        // one a wrong parameter tag without saying which set it was.
        if set.array_ptr().is_none() {
            return Err(Fault::fatal(format!(
                "{named} expected {:?} for the set at {at}, got tag {}",
                Tag::Array,
                set.tag_byte()
            )));
        }
        let one = statement_in(
            dialect,
            encode,
            zone,
            key,
            block,
            &[args[0], args[1], set],
            named,
        )?;
        match &text {
            None => text = Some(one.sql),
            Some(first) if *first == one.sql => {}
            Some(first) => {
                // Both statements stay whole, because they may differ at the end alone.
                let said = first.len().saturating_add(one.sql.len());
                nvs_runtime::affordable(Some(said.saturating_mul(3)), named)?;
                return Err(Fault::thrown_as(
                    ThrownClass::Logic,
                    format!(
                        "{named}: the set at {at} binds `{}` where the first set binds `{first}`. \
                         Two sets whose `inList`s have different lengths are two different \
                         statements. Run each of them with its own call",
                        one.sql
                    ),
                ));
            }
        }
        binds.push(one.binds);
    }

    Ok(Batch {
        key,
        block,
        sql: text.unwrap_or_else(|| sql.to_owned()),
        binds,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The error for a date that no `Core\Time` type has names its column, and a statement may
    /// give the column a very long alias.
    // covers: Core\Db\Connection::query
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_name_of_a_column_with_a_zero_date_stops_at_the_memory_limit() {
        let column = "c".repeat(4 << 20);
        let most = crate::tests::limit::most_past_the_limit_in(|_| {
            drop(unrepresentable_column("query", &column, "date"));
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");
    }

    /// The same agreement for `rule:core-classes/db-error`'s `ErrorKind`, and it fails the same
    /// two ways: a case [`error_kind_case`] never names is a condition a
    /// program can `match` on and never receive, and a name it produces that
    /// [`ERROR_KIND`] does not register is [`error_kind_value`]'s `expect`
    /// firing inside [`statement_failure`] — on the throw path of a real
    /// refusal, which is the one of the two that reaches a request.
    ///
    /// Reading the list off [`EVERY_ERROR_KIND`] is what also guards *that*:
    /// a variant added to the driver's enum and to [`error_kind_case`] but not
    /// to the roster leaves a registered case with nothing describing it, and
    /// the comparison below is where that shows up.
    #[test]
    fn every_db_error_kind_case_is_named() {
        let described: Vec<&'static str> =
            EVERY_ERROR_KIND.into_iter().map(error_kind_case).collect();
        let registered: Vec<&'static str> =
            ERROR_KIND.cases.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            described, registered,
            "`nvs_db::DbErrorKind` and `{ERROR_KIND_NAME}` are one enum, in `rule:core-classes/db-error`'s order — a \
             case added to either belongs in both, and in the same place"
        );
    }

    /// `rule:core-classes/db-transactions`'s retry reads a kind back out of a
    /// thrown `Db\DbError`, so the two
    /// halves of that round trip have to agree for every case — including the
    /// two [`nvs_db::DbErrorKind::is_retryable`] names, which is the only
    /// answer the loop acts on. Each kind is written under the enum tag
    /// (`rule:enums/representation`), which the reading half ignores.
    #[test]
    fn a_kind_written_into_a_throw_reads_back_as_itself() {
        for kind in EVERY_ERROR_KIND {
            assert_eq!(
                error_kind_value(kind).exact_tag(),
                Some(nvs_runtime::Tag::EnumInt),
                "`DbError::kind` is a case, so `is` and a condition read it as one"
            );
            assert_eq!(
                error_kind_of(error_kind_value(kind)),
                Some(kind),
                "`{}` did not survive the round trip",
                error_kind_case(kind)
            );
        }
        assert_eq!(error_kind_of(Value::null()), None);
        let past_the_end = i64::try_from(EVERY_ERROR_KIND.len()).expect("eleven cases");
        assert_eq!(
            error_kind_of(Value::int(past_the_end)),
            None,
            "one past the last ordinal is no case at all"
        );
    }

    /// `rule:core-classes/db-error`'s `driverCode` reaches the throw where the server sent one, and is
    /// left unwritten where it did not.
    ///
    /// **Both sides, because the drivers disagree and the slot cannot be
    /// decided by the class.** MySQL words a refusal with a vendor integer
    /// beside its `SQLSTATE`; PostgreSQL's `SQLSTATE` is its only code, so a
    /// slot filled unconditionally would invent one for it — the failure this
    /// asserts against — and a slot never filled loses the other's, which is
    /// what a program hard-coding `1062` reads. `nvs_db::ServerError` owns why
    /// only one of them has it.
    use crate::db::transaction::discard;

    /// A server's refusal whose sentence quotes a value, as a server's can.
    fn quoting_refusal() -> std::io::Error {
        std::io::Error::other(nvs_db::ServerError {
            kind: nvs_db::DbErrorKind::UniqueViolation,
            sql_state: String::from("23505"),
            severity: String::from("ERROR"),
            message: String::from("duplicate key value (email)=(MARKER@example.com)"),
            constraint: Some(String::from("users_email_key")),
            driver_code: None,
            backend: "postgresql",
        })
    }

    /// The message and the slots of a `DbError` fault.
    fn db_error_parts(fault: Fault) -> (String, Vec<(usize, Value)>) {
        match fault {
            Fault::ThrownWithSlots(ThrownClass::DbError, message, slots) => {
                (message.to_string(), slots.into_vec())
            }
            other => panic!("a server's refusal is a `Db\\DbError`: {other:?}"),
        }
    }

    /// `rule:core-classes/db-parameters`: an `Instant` binds as its
    /// microseconds since the epoch, rounded down, on a UTC connection. On a
    /// connection with another `time_zone` the bind is an `InvalidInput` naming
    /// the block and its zone, which [`statement_failure`] throws as a
    /// `LogicError`.
    #[test]
    fn an_instant_bind_on_a_connection_that_is_not_utc_names_the_block() {
        let block = Value::text("main");
        let at = crate::time::instant_built(
            jiff::Timestamp::new(-1, -1).expect("a moment before the epoch"),
        );

        let micros = instant_micros(at, 0, &block)
            .expect("an `Instant` is recognized")
            .expect("a UTC connection binds it");
        assert_eq!(
            micros, -1_000_001,
            "the nanoseconds below a microsecond are dropped"
        );
        assert!(instant_micros(Value::int(7), 0, &block).is_none());

        let refused = instant_micros(at, 2 * 3_600 + 30 * 60, &block)
            .expect("an `Instant` is recognized")
            .expect_err("a connection that is not UTC refuses it");
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(
            refused.to_string(),
            "a `Core\\Time\\Instant` cannot be bound on `[db.main]`, because its `time_zone` is \
             `+02:30`. An `Instant` is stored in UTC. Set `time_zone = \"UTC\"` in `[db.main]`"
        );
        let west = instant_micros(at, -5 * 3_600, &block)
            .expect("an `Instant` is recognized")
            .expect_err("a zone west of UTC refuses it too");
        assert!(west.to_string().contains("`-05:00`"), "{west}");

        discard(at);
        discard(block);
    }

    /// `rule:core-classes/db-error`: the server's sentence is never in
    /// `message`, and a statement that bound no value carries it on
    /// `serverMessage`.
    #[test]
    fn a_db_error_message_holds_no_server_text() {
        let block = Value::text("main");
        let (message, slots) = db_error_parts(statement_failure(
            QUERY,
            &block,
            Some("insert into users (email) values ('x')"),
            false,
            &quoting_refusal(),
        ));
        assert_eq!(
            message,
            "Core\\Db\\Connection::query: `[db.main]` refused the statement: postgresql ERROR: a row with \
             this key already exists (SQLSTATE 23505)."
        );
        let server_text = slots
            .iter()
            .find(|(slot, _)| *slot == nvs_runtime::SERVER_MESSAGE_SLOT)
            .and_then(|(_, value)| value.as_text());
        assert_eq!(
            server_text,
            Some("duplicate key value (email)=(MARKER@example.com)")
        );
        discard(block);
        for (_, value) in slots {
            discard(value);
        }
    }

    /// `rule:core-classes/db-error`: a statement that bound a value leaves the
    /// server's sentence off the error entirely, and its message says so.
    #[test]
    fn a_statement_with_a_bound_value_leaves_the_servers_text_out() {
        let block = Value::text("main");
        let (message, slots) = db_error_parts(statement_failure(
            QUERY,
            &block,
            Some("insert into users (email) values (?)"),
            true,
            &quoting_refusal(),
        ));
        assert!(!message.contains("MARKER"), "{message}");
        assert!(
            message.ends_with(
                "(SQLSTATE 23505). The server's message is not shown because the statement may \
                 have bound a `secret` value."
            ),
            "{message}"
        );
        assert!(
            slots
                .iter()
                .all(|(slot, _)| *slot != nvs_runtime::SERVER_MESSAGE_SLOT),
            "a bound statement wrote `serverMessage`"
        );
        discard(block);
        for (_, value) in slots {
            discard(value);
        }
    }

    /// A MySQL refusal that quotes a value and carries a driver code.
    fn quoting_mysql_refusal() -> std::io::Error {
        std::io::Error::other(nvs_db::ServerError {
            kind: nvs_db::DbErrorKind::UniqueViolation,
            sql_state: String::from("23000"),
            severity: String::from("ERROR"),
            message: String::from("Duplicate entry 'MARKER' for key 'users.email'"),
            constraint: None,
            driver_code: Some(1062),
            backend: "mysql",
        })
    }

    /// A statement that bound one value, as its call site word `site` says.
    fn bound_statement(site: Value) -> Statement {
        Statement {
            key: 0,
            block: Value::text("main"),
            sql: String::from("insert into users (email) values (?)"),
            binds: Binds::Wire(vec![Some(b"MARKER".to_vec())]),
            plain_binds: false,
        }
        .at(site)
    }

    /// The error a refusal of `statement` throws, as a `DbError`'s parts.
    fn refused_parts(statement: &Statement) -> (String, Vec<(usize, Value)>) {
        db_error_parts(statement_failure(
            QUERY,
            &statement.block,
            Some("insert into users (email) values (?)"),
            statement.withholds_text(),
            &quoting_mysql_refusal(),
        ))
    }

    /// Whether `slots` hold the server's sentence, after asserting that the
    /// message keeps the `SQLSTATE` and the driver code and never the value.
    fn carries_server_text(message: &str, slots: &[(usize, Value)]) -> bool {
        assert!(!message.contains("MARKER"), "{message}");
        assert!(message.contains("23000"), "the SQLSTATE is in {message}");
        assert!(message.contains("1062"), "the driver code is in {message}");
        slots
            .iter()
            .any(|(slot, _)| *slot == nvs_runtime::SERVER_MESSAGE_SLOT)
    }

    /// `rule:core-classes/db-error`: a call site that did not prove its bound
    /// values plain leaves the server's text out, and one that did keeps it.
    #[test]
    fn a_secret_bound_value_leaves_the_servers_text_out_of_the_error() {
        let secret = bound_statement(Value::int(7));
        let (message, slots) = refused_parts(&secret);
        assert!(
            !carries_server_text(&message, &slots),
            "a call that bound a `secret` wrote `serverMessage`"
        );
        assert!(
            message.contains("may have bound a `secret` value"),
            "{message}"
        );
        let plain = bound_statement(Value::int(7 | crate::registry::QUERY_SITE_PLAIN_BINDS));
        let (plain_message, plain_slots) = refused_parts(&plain);
        assert!(
            carries_server_text(&plain_message, &plain_slots),
            "a call with plain binds lost `serverMessage`"
        );
        for value in [secret.block, plain.block] {
            discard(value);
        }
        for (_, value) in slots.into_iter().chain(plain_slots) {
            discard(value);
        }
    }

    /// `rule:core-classes/db-error`: a callable reference's thunk passes the
    /// zero word, so a statement sent through it leaves the server's text out.
    #[test]
    fn a_statement_reached_through_a_callable_leaves_the_servers_text_out() {
        let through_callable = bound_statement(Value::int(0));
        assert!(through_callable.withholds_text());
        let (message, slots) = refused_parts(&through_callable);
        assert!(
            !carries_server_text(&message, &slots),
            "a statement sent through a callable wrote `serverMessage`"
        );
        discard(through_callable.block);
        for (_, value) in slots {
            discard(value);
        }
    }

    /// `sqlState` is a plain `string`, so a server's state reaches it only as five letters or
    /// digits. Anything else a server sends there leaves the property `null`.
    #[test]
    fn a_sql_state_that_is_not_one_never_reaches_the_plain_property() {
        let block = Value::text("main");
        for (sent, kept) in [
            ("23505", Some("23505")),
            ("", None),
            ("<script>alert(1)</script>", None),
            ("23'05", None),
        ] {
            let refused = std::io::Error::other(nvs_db::ServerError {
                kind: nvs_db::DbErrorKind::Other,
                sql_state: String::from(sent),
                severity: String::from("ERROR"),
                message: String::new(),
                constraint: None,
                driver_code: None,
                backend: "postgres",
            });
            let (_, slots) =
                db_error_parts(statement_failure(QUERY, &block, None, false, &refused));
            let state = slots
                .iter()
                .find(|(slot, _)| *slot == nvs_runtime::SQL_STATE_SLOT)
                .and_then(|(_, value)| value.as_text());
            assert_eq!(state, kept, "the server sent {sent:?}");
            for (_, value) in slots {
                discard(value);
            }
        }
        discard(block);
    }

    #[test]
    fn a_driver_code_reaches_the_throw_only_where_the_server_sent_one() {
        let block = Value::text("main");
        let refusal = |driver_code| {
            std::io::Error::other(nvs_db::ServerError {
                kind: nvs_db::DbErrorKind::UniqueViolation,
                sql_state: String::from("23000"),
                severity: String::from("ERROR"),
                message: String::from("duplicate"),
                constraint: None,
                driver_code,
                backend: "mysql",
            })
        };
        let code_in = |fault| match fault {
            Fault::ThrownWithSlots(ThrownClass::DbError, _, slots) => slots
                .iter()
                .find(|(slot, _)| *slot == nvs_runtime::DRIVER_CODE_SLOT)
                .map(|(_, value)| value.as_int()),
            other => panic!("a server's refusal is a `Db\\DbError`: {other:?}"),
        };

        assert_eq!(
            code_in(statement_failure(
                QUERY,
                &block,
                None,
                false,
                &refusal(Some(1062))
            )),
            Some(Some(1062)),
            "MySQL's own integer is what an application reads when the `DbError` kind is \
             not specific enough for it"
        );
        assert_eq!(
            code_in(statement_failure(
                QUERY,
                &block,
                None,
                false,
                &refusal(None)
            )),
            None,
            "and an unwritten slot already reads `null`, which is the whole of \
             what PostgreSQL has to say here"
        );
        discard(block);
    }

    /// `rule:core-classes/db-transactions`'s first hazard, on the member most likely to meet
    /// it: a `$tx` its callable carried out of the `runTransaction()` call still
    /// names a live connection, so a write through it would run outside every
    /// transaction and on whatever that connection is doing now.
    ///
    /// **Asserted through [`statement_of`] rather than [`transaction_of`]**,
    /// because the guard is only worth anything where it sits in the statement
    /// path: the context here has no connection filed under the key, so
    /// [`rendering_of`] is a `Fault::fatal` waiting one line further on, and a
    /// thrown `LogicError` means [`handle_of`] refused first. The two receivers
    /// share one body and one symbol — [`TRANSACTION`] says why — so this is
    /// the only thing that tells `Core\Db\Transaction::execute` apart from the
    /// connection's, and the message it carries is the class it was reached
    /// through rather than the `named` constant, which is the connection's on
    /// both paths.
    // covers: Core\Db\Transaction::execute
    #[test]
    fn a_write_through_an_escaped_transaction_is_refused_before_it_reaches_a_connection() {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        // The last two slots are this class's own: the scope flag
        // `rule:core-classes/db-transactions` clears when the call returns, and
        // the reason a `rollBack` would have left.
        let escaped = |open: bool| {
            crate::instance::build(
                &TRANSACTION,
                [
                    Value::uint(0),
                    Value::text("main"),
                    Value::bool(open),
                    Value::null(),
                ],
            )
        };
        // Only the receiver is read on either path below, the refusal landing
        // before the statement is bound at all.
        let args = |receiver| {
            [
                receiver,
                Value::text("insert into t (name) values (?)"),
                Value::null(),
                Value::null(),
            ]
        };

        let ended = args(escaped(false));
        let refused = statement_of(&mut ctx, &ended, "execute", EXECUTE)
            .err()
            .expect("a transaction whose call has returned refuses every statement");
        match refused {
            Fault::Thrown(ThrownClass::Logic, message) => assert!(
                message.contains(TRANSACTION_NAME) && message.contains("execute"),
                "the ended transaction's refusal names the handle the write was attempted through: {message}"
            ),
            other => panic!("an escaped transaction is a `LogicError`, not {other:?}"),
        }

        // And the other side of the bound: the same instance with its scope
        // still open is past the guard, so what stops it is the missing
        // connection rather than anything this member decided.
        let open = args(escaped(true));
        let past = statement_of(&mut ctx, &open, "execute", EXECUTE)
            .err()
            .expect("no connection is filed under the key this fixture wrote");
        assert!(
            !matches!(past, Fault::Thrown(ThrownClass::Logic, _)),
            "an open transaction reaches the connection lookup: {past:?}"
        );
        // Neither path retains its arguments, so the receiver and the SQL text
        // of each list are still this frame's to release.
        for value in [ended[0], ended[1], open[0], open[1]] {
            discard(value);
        }
    }

    /// `rule:core-classes/db-statement-members`'s empty batch is where
    /// `rule:core-classes/db-transactions`'s scope guard is easiest to
    /// lose: a member that answered `0` for a `$sets` holding nothing, before
    /// it had read its receiver at all, would pass every other assertion in
    /// this tree and still let a program reach a transaction its owning call
    /// had already returned from.
    ///
    /// **The rule is the interface's and not one member's, so the batch path
    /// owes what the single-statement path owes.** [`batch_of`] and
    /// [`statement_of`] read a receiver through the one [`handle_of`], and
    /// what this asserts is that the two **agree** — a batch that grew a
    /// receiver reading of its own would answer plausibly here and disagree
    /// with its neighbour.
    // covers: Core\Db\Transaction::executeMany
    #[test]
    fn an_empty_batch_through_an_escaped_transaction_is_refused_as_a_statement_is() {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        let escaped = || {
            crate::instance::build(
                &TRANSACTION,
                [
                    Value::uint(0),
                    Value::text("main"),
                    Value::bool(false),
                    Value::null(),
                ],
            )
        };
        // A real empty array and not a `null`, because the whole question is
        // what a batch with no work in it does before it reaches a connection.
        let sets = Value::array(NvsArray::new());
        let args = |receiver| {
            [
                receiver,
                Value::text("insert into t (name) values (?)"),
                sets,
                Value::null(),
            ]
        };

        let refusal = |fault| match fault {
            Fault::Thrown(ThrownClass::Logic, message) => message,
            other => panic!("an escaped transaction is a `LogicError`, not {other:?}"),
        };
        let batch = args(escaped());
        let batched = refusal(
            batch_of(&mut ctx, &batch, "executeMany", EXECUTE_MANY)
                .err()
                .expect("an empty batch reads its receiver before it answers `0`"),
        );
        assert!(
            batched.contains(TRANSACTION_NAME) && batched.contains("executeMany"),
            "the refusal names the handle the batch was attempted through: {batched}"
        );

        let statement = args(escaped());
        let single = refusal(
            statement_of(&mut ctx, &statement, "execute", EXECUTE)
                .err()
                .expect("the single-statement path refuses the same receiver"),
        );
        assert_eq!(
            batched.replace("executeMany", "execute"),
            single,
            "one interface, one guard: the two paths differ in the member they name and in \
             nothing else"
        );

        #[expect(
            unsafe_code,
            reason = "the reference released here is the one this frame built, and \
                      neither path above retains its arguments"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(sets) });
        // The receiver and the SQL text of each list are this frame's too.
        for value in [batch[0], batch[1], statement[0], statement[1]] {
            discard(value);
        }
    }

    /// `rule:core-classes/db-transactions`'s scope guard on the read path, and where in that path it
    /// answers: [`crate::db::execute::queried_rows`] reads its receiver through
    /// [`statement_of`] **before** it reads the statement's own `timeout`, so a
    /// transaction whose call has returned is refused for the handle rather
    /// than for anything the options said.
    ///
    /// **The order is the claim, so both halves of it are asserted.** The
    /// arguments below carry a zero `timeout`, which
    /// [`crate::db::execute::statement_deadline`] refuses on its own — asserted
    /// here first, because without it the `LogicError` further down proves only
    /// that *something* refused. A read path that asked its options first would
    /// answer that refusal instead, and a program holding an escaped `$tx`
    /// would be told to fix its duration.
    ///
    /// Reached through `queried_rows` rather than `statement_of`, which is the
    /// only thing that makes this the *read* path's assertion: the buffered
    /// read has a preamble of its own, and a guard reached only from the member
    /// bodies below it is one a later caller can skip.
    // covers: Core\Db\Transaction::query
    #[test]
    fn a_read_through_an_escaped_transaction_is_refused_before_its_options_are_read() {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        // The last two slots are this class's own: the scope flag
        // `rule:core-classes/db-transactions` clears when the call returns, and
        // the reason a `rollBack` would have left.
        let handle = |open: bool| {
            crate::instance::build(
                &TRANSACTION,
                [
                    Value::uint(0),
                    Value::text("main"),
                    Value::bool(open),
                    Value::null(),
                ],
            )
        };
        // A zero is the shortest way to a `timeout` that refuses, and
        // `rule:http-server/no-spelling-for-an-unbounded-wait` is why it is not read as "no bound".
        let zero = crate::time::duration_of(0);
        let args = |receiver| {
            [
                receiver,
                Value::text("select id from t"),
                Value::null(),
                zero,
            ]
        };

        let options = args(handle(true));
        assert!(
            matches!(
                crate::db::execute::statement_deadline(&options, QUERY),
                Err(Fault::Thrown(..))
            ),
            "the options this case carries have to be refusable, or the order below proves nothing"
        );

        let ended = args(handle(false));
        let refused =
            crate::db::execute::queried_rows(&mut ctx, &ended, "query", QUERY, Value::int(0))
                .err()
                .expect("a transaction whose call has returned refuses every statement");
        match refused {
            Fault::Thrown(ThrownClass::Logic, message) => assert_eq!(
                message,
                format!("{TRANSACTION_NAME}::query: transaction scope has ended"),
                "the ended transaction's refusal names the handle the read was attempted through, and says nothing \
                 about the `timeout` it never got to"
            ),
            other => panic!("an escaped transaction is a `LogicError`, not {other:?}"),
        }

        // And the other side of the bound: the same arguments with the scope
        // still open are past the guard, so what stops them is the missing
        // connection rather than anything this member decided.
        let open = args(handle(true));
        let past = crate::db::execute::queried_rows(&mut ctx, &open, "query", QUERY, Value::int(0))
            .err()
            .expect("no connection is filed under the key this fixture wrote");
        assert!(
            !matches!(past, Fault::Thrown(ThrownClass::Logic, _)),
            "an open transaction reaches the connection lookup: {past:?}"
        );

        #[expect(
            unsafe_code,
            reason = "the duration released here is the one this frame built, and \
                      no path above retains its arguments"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(zero) });
        // The receiver and the SQL text of each list are this frame's too.
        for value in [options[0], options[1], ended[0], ended[1], open[0], open[1]] {
            discard(value);
        }
    }

    /// `crate::registry::WRITTEN_CLASS_MEMBERS` is keyed by the class a call is
    /// *resolved to*, so `rule:classes/no-traits`'s delegation puts each written member on it
    /// twice — and `queryAs` is where a missing second row is felt first. That
    /// roster is what the lowering reads to put a descriptor and its two
    /// companions ahead of the receiver, and the member body slices `args[3..]`
    /// because of them: a `Core\Db\Transaction` row nobody wrote would send the
    /// same helper four arguments where it reads seven, losing the class the
    /// call site named.
    ///
    /// **Asserted as agreement over the whole interface rather than for the one
    /// member**, because a single row is what goes missing: a member both
    /// classes declare is written on both of them or on neither, and a `queryEachAs`
    /// added to one spelling alone fails here rather than at a call site.
    // covers: Core\Db\Transaction::queryAs
    #[test]
    fn a_written_member_is_on_the_roster_under_both_of_its_receivers() {
        let shared: Vec<&str> = TRANSACTION
            .instance
            .iter()
            .map(|member| member.name)
            .filter(|name| CONNECTION.instance.iter().any(|twin| twin.name == *name))
            .collect();
        assert!(
            shared.contains(&"queryAs"),
            "the two receivers share the member this case is about: {shared:?}"
        );

        let written = |class: &str| -> Vec<&str> {
            shared
                .iter()
                .copied()
                .filter(|name| crate::registry::takes_written_class(class, name))
                .collect()
        };
        assert_eq!(
            written(TRANSACTION_NAME),
            written(CONNECTION_NAME),
            "one interface, one roster: a member written at its call site is written through \
             either handle"
        );
        assert!(
            written(TRANSACTION_NAME).contains(&"queryAs"),
            "`queryAs` reads its receiver past three leading constants that only this roster puts \
             there"
        );
    }

    /// `rule:classes/no-traits`'s delegation is *one symbol* per shared member, and `queryEach` is
    /// where a second body would be felt first: the walk parks a portal on the
    /// connection, so `rule:core-classes/db-connection-busy-state`'s `LogicError` is thrown by the
    /// connection's own member and names it — `Core\Db\Connection::execute`,
    /// even where the program wrote `$tx->execute(…)`. A forwarding body of the
    /// transaction's own would give that one rule two messages and two places to
    /// decide it.
    ///
    /// **Asserted as agreement over every shared member rather than for
    /// `queryEach` alone**, because one row is what drifts: a member both classes
    /// declare resolves to one helper or the rules underneath it are stated
    /// twice, and a row that grew a symbol of its own fails here rather than at
    /// the call site that meets the second message.
    // covers: Core\Db\Transaction::queryEach
    #[test]
    fn every_member_both_db_handles_declare_resolves_to_the_connections_own_symbol() {
        let paired: Vec<(&str, &str, &str)> = TRANSACTION
            .instance
            .iter()
            .filter_map(|member| {
                CONNECTION
                    .instance
                    .iter()
                    .find(|twin| twin.name == member.name)
                    .map(|twin| (member.name, member.symbol, twin.symbol))
            })
            .collect();
        assert!(
            paired.iter().any(|(name, ..)| *name == "queryEach"),
            "the two receivers share the member this case is about: {paired:?}"
        );

        let apart: Vec<&str> = paired
            .iter()
            .filter(|(_, mine, theirs)| mine != theirs)
            .map(|(name, ..)| *name)
            .collect();
        assert!(
            apart.is_empty(),
            "a shared member resolving to a body of its own states the statement members' rules twice: {apart:?}"
        );
    }

    /// Reduces a return type to the container it names and what one step of the
    /// walk over it yields, so the four rows below compare as two words rather
    /// than as [`CoreTy`]s — which carry an `f64` and are deliberately not
    /// comparable.
    fn walked(ty: &CoreTy) -> Option<(&'static str, &'static str)> {
        match ty {
            CoreTy::InstanceAt(container, [CoreTy::Written(_)]) => Some((container, "written")),
            CoreTy::InstanceAt(container, [CoreTy::Instance(row)]) if *row == ROW_NAME => {
                Some((container, "row"))
            }
            _ => None,
        }
    }

    /// `queryEachAs` is where two axes cross — `queryAs`'s hydration and `queryEach`'s
    /// constant memory — so what it owes is that neither axis moved the other.
    /// A `…As` member answers the container its plain twin answers, at the class
    /// the call site wrote instead of at [`ROW_NAME`]; the pair is the whole
    /// claim, and the container half is what a member cannot decide on its own.
    ///
    /// **Asserted as agreement over every such pair on both receivers rather
    /// than for `queryEachAs` alone.** A member that grew a `Rows` return under a
    /// streaming name, or a plain `Row` under an `As` name, still reads
    /// correctly on its own line and is a different member from the one its name
    /// promises; it fails here. Compared against the *twin's* container rather
    /// than against a written-down name, so adding a sixth `…As` member needs no
    /// edit and is covered the day it lands.
    // covers: Core\Db\Transaction::queryEachAs
    #[test]
    fn every_as_member_answers_its_plain_twins_container_at_the_written_class() {
        let mut checked: Vec<&str> = Vec::new();
        for table in [&TRANSACTION, &CONNECTION] {
            for member in table.instance {
                let Some(plain) = member.name.strip_suffix("As") else {
                    continue;
                };
                let twin = table
                    .instance
                    .iter()
                    .find(|other| other.name == plain)
                    .unwrap_or_else(|| {
                        panic!(
                            "`{}` on `{}` has no `{plain}` twin",
                            member.name, table.name
                        )
                    });
                assert_eq!(
                    walked(&member.return_ty),
                    Some((
                        walked(&twin.return_ty).expect("the twin walks rows").0,
                        "written"
                    )),
                    "`{}` on `{}` does not answer `{plain}`'s container at the written class",
                    member.name,
                    table.name
                );
                checked.push(member.name);
            }
        }
        assert!(
            checked.contains(&"queryEachAs") && checked.contains(&"queryAs"),
            "both hydrating members are on the sweep this case is about: {checked:?}"
        );
    }

    /// Reduces a callable parameter to the two names the case below compares:
    /// the class it hands its callable, and the variable that callable answers.
    fn handed_over(ty: &CoreTy) -> Option<(&'static str, &'static str)> {
        match *ty {
            CoreTy::CallableSig(&[CoreTy::Instance(given)], &CoreTy::Var(answered)) => {
                Some((given, answered))
            }
            _ => None,
        }
    }

    /// The variable a return type names, for the same reason.
    fn answered(ty: &CoreTy) -> Option<&'static str> {
        match *ty {
            CoreTy::Var(name) => Some(name),
            _ => None,
        }
    }

    /// A nested `runTransaction` is the same row as the outermost one, so what
    /// makes `rule:core-classes/db-transactions`'s savepoint nesting compose is
    /// that neither what the callable is handed
    /// nor what the member answers depends on the receiver: the callable is given
    /// a [`TRANSACTION`], and the member answers the very variable that callable
    /// declared. A library opening a transaction for its own writes then reads
    /// the same types inside a caller's transaction as outside one.
    ///
    /// **Asserted as the identity between the callable's answer and the row's,
    /// on every receiver that declares the row.** Either half alone is satisfied
    /// by the wrong shape: a row answering a variable of its own typechecks
    /// against itself and still loses the callable's type at the call site, and
    /// one handing over a [`CONNECTION`] would give a step the four members
    /// that rule keeps off a transaction. The row is declared once and carried twice,
    /// so this is one decision, and the sweep over both receivers is what says
    /// so.
    // covers: Core\Db\Transaction::runTransaction
    #[test]
    fn a_nested_transaction_hands_over_a_transaction_and_answers_its_callables_own_variable() {
        let mut swept: Vec<&str> = Vec::new();
        for table in [&TRANSACTION, &CONNECTION] {
            let row = table
                .instance
                .iter()
                .find(|member| member.name == "runTransaction")
                .unwrap_or_else(|| panic!("`{}` declares `runTransaction`", table.name));
            let (given, callable) = handed_over(&row.params[0]).unwrap_or_else(|| {
                panic!(
                    "`{}::runTransaction` takes the callable it runs first, at one written instance",
                    table.name
                )
            });
            let returned = answered(&row.return_ty).unwrap_or_else(|| {
                panic!(
                    "`{}::runTransaction` answers a type variable and not a concrete type",
                    table.name
                )
            });
            assert_eq!(
                given, TRANSACTION_NAME,
                "`{}::runTransaction` hands its callable `{given}`, which is a receiver `rule:core-classes/db-transactions` keeps four \
                 members off",
                table.name
            );
            assert_eq!(
                callable, returned,
                "`{}::runTransaction` answers `{returned}` where its callable answers `{callable}`, so \
                 a nested call loses the type its call site wrote",
                table.name
            );
            swept.push(table.name);
        }
        assert_eq!(
            swept.len(),
            2,
            "both receivers carry the row this case is about: {swept:?}"
        );
    }

    /// `rollBack` is the one member of [`TRANSACTION`] that takes text and runs
    /// no statement with it, so it is where `rule:security/sink-predicate`'s predicate is
    /// decided rather than copied: a reason is prose for a human, reaches no
    /// parser, and a `tainted` one — "the cart holds ${item}, which is gone" —
    /// is exactly the string a program has to hand.
    ///
    /// **Asserted as the biconditional over every text parameter the class
    /// takes**, because either half alone is satisfied by the wrong table. A
    /// `reason` that drifted to `Sink` would push callers to launder text no
    /// sink ever reads, and a `sql` that drifted off `Sink` would take a tainted
    /// statement — and the two are one decision made per parameter, so what
    /// guards them is one rule and not two lists.
    // covers: Core\Db\Transaction::rollBack
    #[test]
    fn a_transaction_takes_text_as_a_sink_exactly_where_that_text_is_the_statement() {
        let mut seen: Vec<(&str, bool, bool)> = Vec::new();
        for member in TRANSACTION.instance {
            for (name, ty) in member.names.iter().zip(member.params) {
                let CoreTy::Text(qual) = ty else {
                    continue;
                };
                seen.push((member.name, *name == "sql", matches!(qual, Qual::Sink)));
            }
        }

        let wrong: Vec<&(&str, bool, bool)> = seen
            .iter()
            .filter(|(_, is_statement, is_sink)| is_statement != is_sink)
            .collect();
        assert!(
            wrong.is_empty(),
            "a text parameter is a sink exactly where it is the statement: {wrong:?}"
        );
        assert!(
            seen.contains(&("rollBack", false, false)),
            "`rollBack`'s reason is the text this case is about: {seen:?}"
        );
        assert!(
            seen.iter()
                .filter(|(_, is_statement, _)| *is_statement)
                .count()
                >= 4,
            "every statement-running member is on the sweep: {seen:?}"
        );
    }

    /// A list of the values given, each with a reference of its own.
    fn list_of(values: &[Value]) -> Value {
        let mut list = NvsArray::new();
        for value in values {
            #[expect(unsafe_code, reason = "the caller holds each value past this call")]
            let own = unsafe { OwnedValue::retained(*value) };
            list.append(own.into_raw());
        }
        Value::array(list)
    }

    /// A connection to a SQLite database in memory with one table, filed on `ctx`.
    pub(crate) fn sqlite_connection(ctx: &mut nvs_runtime::Ctx) -> Value {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query("create table notes (body text)", Vec::new())
            .expect("the schema is applied");
        let filed = Box::new(nvs_db::Connection::Sqlite(conn));
        let key = ctx.hold_open_connection(None, None, filed);
        let slots = [Value::uint(key), Value::text("main")];
        crate::instance::build(&CONNECTION, slots)
    }

    /// The most bytes `helper` holds past its memory limit, for one statement on a SQLite
    /// connection of its own.
    fn past_on_sqlite(helper: nvs_runtime::Helper, sql: Value, params: Value) -> usize {
        crate::tests::limit::most_past_the_limit_in(|ctx| {
            let connection = sqlite_connection(ctx);
            let args = [connection, sql, params, Value::null(), Value::int(0)];
            if let Ok(answer) = nvs_runtime::call(helper, ctx, &args) {
                discard(answer);
            }
            discard(connection);
        })
    }

    /// A statement that names one list many times gets the markers of the list each time. The text
    /// and the places of the values are asked of the memory limit at each of them. A statement with
    /// many names asks for its table of names too.
    // covers: Core\Db::inList
    #[cfg_attr(miri, ignore = "it binds many thousand values many times")]
    #[test]
    fn a_list_that_a_statement_names_many_times_stops_at_the_memory_limit() {
        let numbers: Vec<Value> = (0..50_000).map(Value::int).collect();
        let mut one = NvsArray::new();
        one.set(
            NvsStr::new(b"ids"),
            crate::instance::build(&IN_LIST, [list_of(&numbers)]),
        );
        let one = OwnedValue::from(one);
        let often = OwnedValue::text(&format!("select 1{}", " or 1 in :ids".repeat(40)));

        let mut many = NvsArray::new();
        let mut names = String::from("select 1");
        for at in 0..40_000 {
            many.set(NvsStr::new(format!("n{at}").as_bytes()), Value::int(at));
            names.push_str(&format!(" or :n{at}"));
        }
        let many = OwnedValue::from(many);
        let names = OwnedValue::text(&names);

        let mut past = Vec::new();
        for driver in [
            nvs_db::Driver::Postgres,
            nvs_db::Driver::MySql,
            nvs_db::Driver::SqlServer,
            nvs_db::Driver::Sqlite,
        ] {
            let (dialect, encode) = crate::db::pool::rendering_for(driver);
            for (what, sql, params) in [("one list", &often, &one), ("many names", &names, &many)] {
                let args = [Value::null(), sql.get(), params.get()];
                let most = crate::tests::limit::most_past_the_limit_in(|_| {
                    drop(statement_in(
                        dialect,
                        encode,
                        0,
                        0,
                        Value::null(),
                        &args,
                        QUERY,
                    ));
                });

                past.push((what, dialect, most));
            }
        }
        assert!(
            past.iter().all(|(_, _, past)| *past < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// Each set of a batch rewrites the whole statement, so each one reads the deadline.
    // covers: Core\Db\Connection::executeMany
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn the_sets_of_a_batch_stop_at_an_expired_deadline() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let connection = sqlite_connection(&mut ctx);
        let sql = Value::text("insert into notes (body) values (?)");
        let set = list_of(&[Value::int(1)]);
        let sets = list_of(&[set, set]);
        let args = [connection, sql, sets];
        let named = "Core\\Db\\Connection::executeMany";
        let before = batch_of(&mut ctx, &args, "executeMany", named).is_ok();
        ctx.expire_deadline();
        let after = batch_of(&mut ctx, &args, "executeMany", named).is_ok();
        for value in [connection, sql, set, sets] {
            discard(value);
        }
        assert_eq!([before, after], [true, false]);
    }

    /// A statement copies each bound value for its driver, once per marker that names it. All of
    /// the copies are asked of the memory limit before the first one, and so is the room of the
    /// markers that a long list expands to.
    // covers: Core\Db\Connection::executeMany
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn the_bound_values_of_a_statement_stop_at_the_memory_limit() {
        use crate::db::{execute, stream};
        const LENGTH: usize = 4 << 20;

        let text = Value::text(&"v".repeat(LENGTH));
        let octets = Value::bytes(NvsStr::new(&vec![b'v'; LENGTH]));
        let one = list_of(&[text]);
        let one_of_bytes = list_of(&[octets]);
        let sets = list_of(&[one, one, one]);
        let nothing = Value::array(NvsArray::new());
        let empty_sets = list_of(&vec![nothing; 100_000]);
        let mut named = NvsArray::new();
        #[expect(unsafe_code, reason = "this case holds the text until its end")]
        let body = unsafe { OwnedValue::retained(text) };
        named.set(NvsStr::new(b"body"), body.into_raw());
        let named = Value::array(named);
        let numbers: Vec<Value> = (0..200_000).map(Value::int).collect();
        let in_list = crate::instance::build(&IN_LIST, [list_of(&numbers)]);
        let many = list_of(&[in_list]);

        let single = Value::text("select length(?)");
        let repeated = Value::text("select length(:body) + length(:body) + length(:body)");
        let listing = Value::text("select 1 where 1 in (?)");
        let write = Value::text("insert into notes (body) values (?)");
        let write_nothing = Value::text("delete from notes where 1 = 0");

        let query = execute::nvs_core_db_connection_query::HELPER;
        let one_write = execute::nvs_core_db_connection_execute::HELPER;
        let batch = execute::nvs_core_db_connection_execute_many::HELPER;
        let walk = stream::nvs_core_db_connection_query_each::HELPER;
        let mut past = vec![
            ("a query", past_on_sqlite(query, single, one)),
            (
                "a query of bytes",
                past_on_sqlite(query, single, one_of_bytes),
            ),
            ("a repeated name", past_on_sqlite(query, repeated, named)),
            ("a long list", past_on_sqlite(query, listing, many)),
            ("a write", past_on_sqlite(one_write, write, one)),
            ("a batch", past_on_sqlite(batch, write, sets)),
            (
                "a batch of empty sets",
                past_on_sqlite(batch, write_nothing, empty_sets),
            ),
            ("a walk", past_on_sqlite(walk, single, one)),
        ];
        for (driver, name) in [
            (nvs_db::Driver::Postgres, "PostgreSQL"),
            (nvs_db::Driver::MySql, "MySQL"),
            (nvs_db::Driver::SqlServer, "SQL Server"),
        ] {
            let (dialect, encode) = crate::db::pool::rendering_for(driver);
            for (sql, params) in [
                (single, one),
                (single, one_of_bytes),
                (repeated, named),
                (listing, many),
            ] {
                let args = [Value::null(), sql, params];
                let most = crate::tests::limit::most_past_the_limit_in(|_| {
                    drop(statement_in(
                        dialect,
                        encode,
                        0,
                        0,
                        Value::null(),
                        &args,
                        QUERY,
                    ));
                });
                past.push((name, most));
            }
        }
        for value in [
            text,
            octets,
            one,
            one_of_bytes,
            sets,
            nothing,
            empty_sets,
            named,
            in_list,
            many,
            single,
            repeated,
            listing,
            write,
            write_nothing,
        ] {
            discard(value);
        }
        assert!(
            past.iter().all(|(_, past)| *past < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }
}
