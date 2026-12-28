//! The four executing members, and the per-driver arms beneath them.
//!
//! `query`, `queryAs`, `execute` and `executeMany` are one shape over five
//! drivers, so everything that varies is pushed to the bottom of this module:
//! the `*_rows` and `*_write` pairs are where a driver's own result becomes a
//! `Core\Db\Rows` or a `Core\Db\Write`.
//!
//! **SQLite is the one that cannot be written like the others.** Its cells
//! carry a storage class and not a type, so its columns are decoded against
//! what the column *declared* — `rule:core-classes/db-column-types` for that
//! driver, and the reason its decode sits here in full rather than beside the
//! others in [`mod@super::column`].

use super::*;

/// The ABI slot `rule:core-classes/db-statement-members`'s `{ timeout?: Duration }` arrives in, on every
/// statement member.
///
/// One constant for all five, because the bag flattens to one trailing argument
/// and all five have the same three in front of it — the receiver, the statement
/// and its values. `queryAs` reads it here too: `crate::registry::WRITTEN_CLASS_MEMBERS`'
/// three leading constants are sliced off before [`queried_rows`] sees the
/// arguments at all, so the slot is the same number on both sides of that slice.
pub(super) const STATEMENT_TIMEOUT_ARG: usize = 3;

/// The instant this statement must have answered by, or `None` for a call that
/// named no `timeout`.
///
/// [`super::open::deadline_of`]'s twin for the statement path, reading the same
/// `Core\Time\Duration` off the same kind of slot. The two are separate
/// functions rather than one over an index because they refuse in their own
/// member's name, and a `connect` timeout and a statement timeout are bounds on
/// different things that a diagnostic should never blur.
///
/// # Errors
///
/// A thrown `RuntimeError` for a duration that is zero or negative — `rule:http-server/no-spelling-for-an-unbounded-wait`
/// has no spelling for an unbounded wait and a zero one is that spelling said
/// quietly — and a [`Fault::fatal`] for a slot that is neither a `Duration` nor
/// `Tag::Null`, which the row's type rules out.
pub(super) fn statement_deadline(
    args: &[Value],
    member: &str,
) -> Result<Option<std::time::Instant>, Fault> {
    if matches!(args[STATEMENT_TIMEOUT_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let nanos = crate::time::nanos_of(args, STATEMENT_TIMEOUT_ARG, "timeout")?;
    if nanos <= 0 {
        return Err(Fault::thrown(format!(
            "{member}: `timeout` must be a positive duration, and this one is {nanos}ns"
        )));
    }
    Ok(Some(
        std::time::Instant::now() + std::time::Duration::from_nanos(nanos.unsigned_abs()),
    ))
}

/// [`filed_connection`], with the statement's `timeout` deadline filed on it
/// before the statement goes out.
///
/// **Every statement path goes through this and not through
/// [`filed_connection`]**, including the ones whose caller named no timeout: the
/// bound belongs to the connection rather than to a call, so a statement that
/// named none has to *lift* the one the statement before it named. The other end
/// of that rule is [`warm_connection`], which lifts it again before the pool's
/// reset (`rule:security/db-pool-reset-is-a-boundary`) — the one exchange no
/// program's clock may bound.
///
/// `nvs_db::Connection::set_deadline` owns what the instant reaches on each
/// driver: the socket on the four with a wire, and the lock wait on SQLite.
///
/// # Errors
///
/// [`filed_connection`]'s, plus a thrown `RuntimeError` for a connection that
/// would not take the bound at all — which only the SQLite arm can report.
pub(super) fn bound_connection<'a>(
    ctx: &'a mut nvs_runtime::Ctx,
    key: u64,
    named: &str,
    deadline: Option<std::time::Instant>,
) -> Result<&'a mut nvs_db::Connection, Fault> {
    // A SQLite writer with no deadline of its own waits for another's lock
    // until the request's wall deadline, or `LOCK_WAIT` for a request with
    // none. That wait runs on the blocking pool, where the scheduler cannot
    // end it, so the job is handed the instant itself.
    let lock_wait = deadline.is_none().then(|| {
        ctx.off_core_deadline()
            .unwrap_or_else(|| std::time::Instant::now() + nvs_db::sqlite::LOCK_WAIT)
    });
    // A SQLite statement runs on the blocking pool, where the request's CPU
    // time is charged only once it returns, so it is handed what is left and
    // stops itself there. A request with no ceiling, or on a thread the
    // watchdog does not charge, files none.
    // A wire driver's wait for the reply parks on the core and takes the
    // statement's own deadline alone. The scheduler ends that park at the
    // request's wall deadline, and the member then ends with the wall-time
    // `FATAL`, which no `catch` sees.
    let cpu_left = (ctx.cpu_limit() > 0)
        .then(nvs_host::watchdog::running_spent)
        .flatten()
        .map(|spent| std::time::Duration::from_nanos(ctx.cpu_limit()).saturating_sub(spent));
    let connection = filed_connection(ctx, key, named)?;
    connection
        .set_statement_deadline(deadline, lock_wait, cpu_left)
        .map_err(|refused| {
            Fault::thrown(format!(
                "{named}: the connection would not take a `timeout`: {refused}"
            ))
        })?;
    Ok(connection)
}

/// How long a connection waits to settle after a cancel when its `connect` or
/// `open` named no `timeout`.
///
/// `[db.<name>.pool] acquire`'s default, because both bound a wait for a
/// connection that a request needs before it can go on.
pub const SETTLE_WITHIN: std::time::Duration = nvs_config::defaults::DB_POOL_ACQUIRE;

/// Cancels the statement an interrupted read left running on `connection`, and
/// answers whether the connection is back in a known state within `within`.
///
/// `rule:concurrency/a-deadline-bounds-the-cancel-not-the-return`:
/// `nvs_db::Connection::settle` sends the driver's cancel and reads the wire
/// back to a boundary. A connection that settles is idle and the release pools
/// it. One that misses `within`, or whose driver sends no cancel, stays
/// poisoned and the release closes it. A connection that is not poisoned
/// answers `true` and nothing is sent.
///
/// **What it spends:** the wait, up to `within`, on the request whose
/// deadline fired, and one short-lived second connection on PostgreSQL, MySQL
/// and MariaDB.
pub fn settle_interrupted(
    connection: &mut nvs_db::Connection,
    within: std::time::Duration,
) -> bool {
    if connection.state() != nvs_db::State::Poisoned {
        return true;
    }
    connection
        .settle(std::time::Instant::now() + within)
        .is_ok()
}

/// [`settle_interrupted`] for the connection filed under `key`, bounded by the
/// `timeout` its `connect` or `open` named, or [`SETTLE_WITHIN`].
///
/// Every member whose statement failed calls this before the failure reaches
/// the program, so the wait is part of the call the deadline stopped. A key
/// that names no open connection settles nothing.
pub(super) fn settle_filed(ctx: &mut nvs_runtime::Ctx, key: u64) {
    let within = ctx.connection_timeout(key).unwrap_or(SETTLE_WITHIN);
    let filed = ctx
        .open_connection_mut(key)
        .and_then(|held| held.as_any_mut().downcast_mut::<nvs_db::Connection>());
    if let Some(connection) = filed {
        settle_interrupted(connection, within);
    }
}

/// `result`, after [`settle_filed`] has run on `key` if it is an error.
pub(super) fn settled<T>(
    ctx: &mut nvs_runtime::Ctx,
    key: u64,
    result: Result<T, Fault>,
) -> Result<T, Fault> {
    if result.is_err() {
        settle_filed(ctx, key);
    }
    result
}

/// A connection `rule:core-classes/db-transactions`'s commands are written for, borrowed as one thing.
///
/// The drivers spell a transaction differently — `nvs_db::mysql`'s `begin`
/// owns the differences, from `START TRANSACTION` down to the release a nested
/// rollback does not owe — but they answer the same four questions, and
/// `runTransaction` asks them at five points around a callable it does not control.
/// An enum here rather than a trait in `nvs-db`: which commands a backend sends
/// is exactly what differs between drivers and stays inside each one, and what
/// this needs is the *call sites* flattened rather than the drivers.
///
/// The key and the block are passed to [`transacting`] rather than a
/// [`Statement`] or a [`Batch`], because they are the only two fields it reads
/// and a batch is not a statement — the alternative is a `Statement` built with
/// an empty `binds` purely to reach this, which would be a shape nothing else
/// in this module means.
pub(super) enum Transacting<'a> {
    /// The transaction commands over the extended-query protocol's simple
    /// `Query`.
    Postgres(&'a mut nvs_db::PgConn),
    /// The transaction commands over `COM_QUERY`, with an isolation level as a
    /// command of its own.
    MySql(&'a mut nvs_db::MySqlConn),
    /// The same commands over the same framing — `nvs_db::mysql`'s `begin`,
    /// `commit` and `roll_back` are what `nvs_db::MariaConn` delegates to, as
    /// [`Framed`] says of the send path.
    MariaDb(&'a mut nvs_db::MariaConn),
    /// The transaction commands over `SQL_BATCH`, in T-SQL's own vocabulary and
    /// with the two differences `nvs_db::tds`'s `begin` owns: there is no
    /// read-only transaction to ask for, and an isolation level is a *session*
    /// setting this driver has to put back when the outermost transaction ends.
    SqlServer(&'a mut nvs_db::TdsConn),
    /// The transaction commands as ordinary SQL — `BEGIN`, `SAVEPOINT`,
    /// `RELEASE` — sent by a call on `nvs_host`'s blocking pool rather than over
    /// a wire, which is the one thing this arm does not share with the other four
    /// and is entirely `nvs_db::sqlite`'s to hold. What it does differently in
    /// *this* module's terms is only its refusals: `nvs_db::SqliteConn::begin`
    /// accepts all five isolation levels, SQLite being always serializable, and
    /// refuses `readOnly` at any depth because the property belongs to how the
    /// database was opened rather than to a transaction.
    Sqlite(&'a mut nvs_db::SqliteConn),
}

impl Transacting<'_> {
    /// How many nested transaction levels are open — 0 outside a transaction.
    pub(super) fn depth(&self) -> u32 {
        match self {
            Transacting::Postgres(postgres) => postgres.depth(),
            Transacting::MySql(mysql) => mysql.depth(),
            Transacting::MariaDb(maria) => maria.depth(),
            Transacting::SqlServer(tds) => tds.depth(),
            Transacting::Sqlite(sqlite) => sqlite.depth(),
        }
    }

    /// The outermost transaction's `BEGIN`, or the `SAVEPOINT` a nested call
    /// opens.
    ///
    /// # Errors
    ///
    /// As the driver's own `begin`, including the refusal of a nested call that
    /// asked for either option.
    pub(super) fn begin(
        &mut self,
        isolation: Option<nvs_db::Isolation>,
        read_only: bool,
    ) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Transacting::Postgres(postgres) => postgres.begin(isolation, read_only),
            Transacting::MySql(mysql) => mysql.begin(isolation, read_only),
            Transacting::MariaDb(maria) => maria.begin(isolation, read_only),
            Transacting::SqlServer(tds) => tds.begin(isolation, read_only),
            Transacting::Sqlite(sqlite) => sqlite.begin(isolation, read_only),
        }
    }

    /// The outermost transaction's `COMMIT`, or the release that closes a nested
    /// level.
    ///
    /// # Errors
    ///
    /// As the driver's own `commit`.
    pub(super) fn commit(&mut self) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Transacting::Postgres(postgres) => postgres.commit(),
            Transacting::MySql(mysql) => mysql.commit(),
            Transacting::MariaDb(maria) => maria.commit(),
            Transacting::SqlServer(tds) => tds.commit(),
            Transacting::Sqlite(sqlite) => sqlite.commit(),
        }
    }

    /// The outermost transaction's `ROLLBACK`, or the undo of a nested level.
    ///
    /// # Errors
    ///
    /// As the driver's own `roll_back`.
    pub(super) fn roll_back(&mut self) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Transacting::Postgres(postgres) => postgres.roll_back(),
            Transacting::MySql(mysql) => mysql.roll_back(),
            Transacting::MariaDb(maria) => maria.roll_back(),
            Transacting::SqlServer(tds) => tds.roll_back(),
            Transacting::Sqlite(sqlite) => sqlite.roll_back(),
        }
    }
}

/// The connection filed under `key`, as the driver
/// `rule:core-classes/db-transactions`'s commands run on.
///
/// **Total, and no longer a place a driver can be turned away.** It refused a
/// `sqlite` block while `nvs_db::sqlite` had the commands and this enum had no
/// arm over them; every `nvs_db::Connection` variant has one now, so the
/// roster this refusal rendered would have had nothing to leave out and the
/// message an operator read is gone rather than kept as an unreachable arm.
/// The `[db.<name>]` block the caller holds is no longer passed either — it was
/// here to be *named* in that sentence, and the one failure left names the key
/// instead because it is this crate's bookkeeping rather than a program's
/// configuration.
///
/// # Errors
///
/// A [`Fault::fatal`] for a key the request's own table does not hold, which is
/// this crate's paste error rather than a program's.
pub(super) fn transacting<'a>(
    ctx: &'a mut nvs_runtime::Ctx,
    key: u64,
    named: &str,
) -> Result<Transacting<'a>, Fault> {
    Ok(transacting_of(filed_connection(ctx, key, named)?))
}

/// `connection` as the driver the transaction commands run on, which every
/// variant is.
fn transacting_of(connection: &mut nvs_db::Connection) -> Transacting<'_> {
    match connection {
        nvs_db::Connection::Postgres(postgres) => Transacting::Postgres(postgres),
        nvs_db::Connection::MySql(mysql) => Transacting::MySql(mysql),
        nvs_db::Connection::MariaDb(maria) => Transacting::MariaDb(maria),
        nvs_db::Connection::SqlServer(tds) => Transacting::SqlServer(tds),
        nvs_db::Connection::Sqlite(sqlite) => Transacting::Sqlite(sqlite),
    }
}

/// How many nested transaction levels are open on the connection filed under
/// `key` — 0 outside a transaction.
///
/// For a member that is not one of `rule:core-classes/db-transactions`' own and
/// has to know whether the statement it just ran is committed yet:
/// `Core\Queue::push`, which announces a job only once it is durable.
///
/// # Errors
///
/// As [`transacting`].
pub(crate) fn open_levels(ctx: &mut nvs_runtime::Ctx, key: u64, named: &str) -> Result<u32, Fault> {
    Ok(transacting(ctx, key, named)?.depth())
}

/// Whether a transaction level is open on a connection this request holds
/// other than the one filed under `own`.
///
/// For `Core\Queue::push`, which writes on its own connection and has to know
/// when the caller's transaction is on a different one: the job then commits
/// on its own, and the row records that
/// (`rule:concurrency/foreign-connection-enqueue-is-counted`). A closed entry
/// and a connection that is not `nvs-db`'s have no level open, so neither
/// counts.
///
/// **What it spends:** a walk over the connections the request holds, and no
/// allocation.
pub(crate) fn foreign_level_open(ctx: &mut nvs_runtime::Ctx, own: u64) -> bool {
    let mut key = 1;
    while ctx.connection_is_filed(key) {
        let open = key != own
            && ctx
                .open_connection_mut(key)
                .and_then(|held| held.as_any_mut().downcast_mut::<nvs_db::Connection>())
                .is_some_and(|connection| transacting_of(connection).depth() > 0);
        if open {
            return true;
        }
        key += 1;
    }
    false
}

nvs_runtime::nvs_helper! {
    /// `Core\Db\Connection::query(string $sql, array<mixed> $params): Db\Rows`
    /// — `rule:core-classes/db-statement-members`'s buffered statement, and the first member of
    /// `Core\Db\Queryable` to land.
    ///
    /// **Every row is read before this returns**, which is that rule's default
    /// and the whole difference between this and `queryEach`: the connection is at
    /// a message boundary again by the time the caller has its answer, so the
    /// loop that reads rows and writes per row — the commonest one in web
    /// programming — needs no second connection and cannot meet
    /// `rule:core-classes/db-connection-busy-state` at runtime. [`ROWS`] is
    /// where what that spends is written down.
    ///
    /// **The bind order is the rewriter's and not the array's.**
    /// `rule:core-classes/db-parameters`' `rewrite` answers one `Source` per
    /// marker, and a repeated `:name` on a numbered dialect is one marker read
    /// twice — so the values go out in the order the *statement* asks for them,
    /// which is why nothing here counts placeholders itself and why an
    /// `inList`'s expansion needs no second pass.
    fn nvs_core_db_connection_query(ctx, args: [5]) {
        // `crate::registry::QUERY_SITE_MEMBERS`' call site id is the last argument.
        let answered = queried_rows(ctx, args, "query", QUERY, args[4])?;
        Ok(crate::instance::build(
            &ROWS,
            [
                Value::array(answered.rows),
                Value::null(),
                Value::array(answered.columns),
            ],
        ))
    }
}

/// What one statement answered, in the two shapes a [`ROWS`] holds it in.
///
/// The pair rather than the rows alone because they come out of one borrow and
/// are wanted at one place: [`ROWS_COLUMNS_SLOT`] says why the description is
/// built at query time, and the alternative — handing back a `Vec<PgColumn>`
/// for the caller to build objects from — would put half of that at each of
/// [`nvs_core_db_connection_query`] and
/// [`nvs_core_db_connection_query_as`] instead of neither.
pub(super) struct Answered {
    /// Every row, as [`ROWS_SLOT`] holds them.
    ///
    /// `pub(super)` for [`mod@super::schema`]'s catalog reads, which are the
    /// one caller that wants the rows without a `Core\Db\Rows` around them:
    /// `rule:core-classes/schema-introspection`'s introspection is two ordinary statements whose answer
    /// becomes a schema value rather than something a program sees.
    pub(super) rows: NvsArray,
    /// One [`COLUMN`] per described column, as [`ROWS_COLUMNS_SLOT`] holds
    /// them.
    columns: NvsArray,
}

/// One statement's rows and the columns it described, as the two arrays a
/// [`ROWS`] holds — the whole of what `query` and `queryAs` share, which is
/// everything except which class the result carries.
///
/// **`args` starts at the receiver**, so `queryAs` hands over the slice past
/// [`crate::registry::WRITTEN_CLASS_MEMBERS`]' three leading constants and both
/// members read one shape here. Nothing about the statement differs between
/// them: `rule:core-classes/db-statement-members` gives them one signature and
/// one binding rule, and hydration is a
/// property of the result rather than of the wire.
///
/// # Errors
///
/// [`statement_of`]'s refusals, a thrown `RuntimeError` for a driver with no
/// send path yet, [`statement_failure`] for anything the server refused, and
/// [`column_value`]'s or [`mysql_column_value`]'s for a column whose value has
/// no Novis representation.
///
/// `site` is the call's query site id, which the span records when it is
/// traced, and the zero id for a statement no call of the program wrote.
pub(super) fn queried_rows(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    member: &str,
    named: &str,
    site: Value,
) -> Result<Answered, Fault> {
    let statement = statement_of(ctx, args, member, named)?.at(site);
    // Read before the connection is in hand, because the refusal for a
    // nonsensical duration is the caller's mistake and owes no round trip.
    let deadline = statement_deadline(args, named)?;
    // The `$sql` argument read a second time rather than [`Statement::sql`]:
    // what a refusal names is the text the program wrote, where that field is
    // the placeholder rewrite of it. The tag is already known good —
    // `statement_of` refused anything else above — so the `None` arm here is
    // unreachable and costs no message of its own.
    let source = args[1].as_text();
    let sending: Vec<Option<&[u8]>> = statement.binds.wire();
    // Read before the statement takes the context, because it holds it for as
    // long as the rows do — see [`QueryWatch`] for the rest.
    let watch = QueryWatch::of(ctx, &statement.block).at(site);
    // The event is filed after the match and not inside it, because a driver's
    // rows borrow the connection and the connection borrows the context — so
    // the arm that read the span is still holding the thing the span is filed
    // on. Each arm hands back what [`QueryWatch::taken`] took, which is `None`
    // where nothing is reading rather than where a driver has no span.
    let read = match bound_connection(ctx, statement.key, named, deadline)? {
        nvs_db::Connection::Postgres(postgres) => {
            postgres_rows(postgres, &statement, &sending, source, watch, named)
        }
        nvs_db::Connection::MySql(mysql) => mysql_rows(
            Framed::MySql(mysql),
            &statement,
            &sending,
            source,
            watch,
            named,
        ),
        nvs_db::Connection::MariaDb(maria) => mysql_rows(
            Framed::MariaDb(maria),
            &statement,
            &sending,
            source,
            watch,
            named,
        ),
        nvs_db::Connection::SqlServer(tds) => {
            tds_rows(tds, &statement, &sending, source, watch, named)
        }
        // The one arm that does not read `sending`: its parameters went out as
        // storage classes, which [`Binds`] holds separately and this driver
        // takes owned.
        nvs_db::Connection::Sqlite(sqlite) => sqlite_rows(sqlite, &statement, source, watch, named),
    };
    // A read stopped at the memory ceiling ends the request with the limit's
    // `FATAL`, which names the ceiling and the reading, and no `catch` sees it.
    // [`rows_fit`]'s own fault is only for a caller with no context to ask.
    let (answered, taken) =
        settled(ctx, statement.key, read).map_err(|fault| ctx.memory_breach().unwrap_or(fault))?;
    watch.file(ctx, taken);
    Ok(answered)
}

/// Whether the rows read so far still fit in the request's memory ceiling,
/// asked after every row a buffered read appends.
///
/// **Per row, because a row is the step the read controls.** A row's values
/// allocate through the ctx-less value helpers, which raise the poll flag at
/// the crossing but reach no poll inside the loop. So without this the
/// request held its whole result before anything stopped it. The check is
/// two thread-local reads per row, beside the allocations each row already
/// makes. `rule:programs/memory-priority` is the bound it keeps, and `queryEach`
/// needs none of this because it returns to the program between rows.
///
/// # Errors
///
/// A [`Fault::fatal`] once the request holds more than its ceiling.
/// [`queried_rows`] replaces it with [`nvs_runtime::Ctx::memory_breach`]'s.
fn rows_fit(named: &str) -> Result<(), Fault> {
    if nvs_runtime::budget::over_ceiling() {
        return Err(Fault::fatal(format!(
            "{named}: the rows do not fit in the request's memory limit"
        )));
    }
    Ok(())
}

/// `rule:core-classes/db-statement-members`'s `Write`, as the driver answered it and before it becomes the
/// instance.
///
/// Two `Option`s and not two numbers: `Db\Write` declares both fields `?uint`,
/// and the absence is a different fact from a zero on both drivers — a command
/// that carries no affected count at all, and a statement that generated no id.
pub(super) struct Written {
    /// The server's own affected count, `None` for a command that carries none.
    changed: Option<u64>,
    /// `Db\Write`'s `lastId`, `None` where the statement generated no id.
    last_id: Option<u64>,
}

impl Written {
    /// What a driver whose protocol carries no generated key at all reports:
    /// the affected count it did carry, and `lastId` absent.
    ///
    /// The absence belongs to the driver rather than to the statement, and
    /// [`tds_write`] is its one caller and argues why SQL Server has nothing to
    /// read. A constructor rather than a literal in that arm so a case can
    /// build what the arm reports without a connection to run a statement on.
    pub(super) fn keyless(changed: Option<u64>) -> Written {
        Written {
            changed,
            last_id: None,
        }
    }
}

/// The [`WRITE`] a caller is handed, out of what the driver arm reported.
///
/// The first slot folds an absent count to `0` and the second keeps the
/// absence, so `affected` and `changed` are both answered off one build; the
/// third is `lastId`, `null` wherever the arm reported no id. One function
/// rather than a literal inside the member, because all five arms end here and
/// a case can then read what each of them answers with no server to ask.
pub(super) fn write_object(written: &Written) -> Value {
    crate::instance::build(
        &WRITE,
        [
            Value::uint(written.changed.unwrap_or(0)),
            written.changed.map_or_else(Value::null, Value::uint),
            written.last_id.map_or_else(Value::null, Value::uint),
        ],
    )
}

/// A result's column names as row keys, made once for every row it has.
///
/// Every row of one result has the same keys, so each row takes another
/// reference to these strings and allocates none of its own. A key is never
/// written in place, so a row that is changed later separates as any shared
/// string does. A stream keeps the list from [`Self::to_list`] in its own slot
/// and reads it back on each step with [`Self::of_list`].
///
/// **What it spends:** one string per column for as long as the result is
/// being read. Per row it saves one string per column.
pub(super) struct RowKeys(Vec<NvsStr>);

impl RowKeys {
    /// The keys for columns named `names`, in column order.
    pub(super) fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self(
            names
                .into_iter()
                .map(|name| NvsStr::new(name.as_bytes()))
                .collect(),
        )
    }

    /// The keys a [`Self::to_list`] wrote, or `None` for any other value.
    pub(super) fn of_list(list: Value) -> Option<Self> {
        let list = list.as_array()?;
        let mut keys = Vec::with_capacity(list.count());
        let mut slot = list.next_slot(0);
        while let Some(at) = slot {
            keys.push(list.value_at(at)?.str_handle()?);
            slot = list.next_slot(at + 1);
        }
        Some(Self(keys))
    }

    /// These keys as a list of strings, for a value slot to keep.
    pub(super) fn to_list(&self) -> Value {
        let mut list = NvsArray::with_capacity(self.0.len());
        for key in &self.0 {
            #[expect(
                clippy::disallowed_methods,
                reason = "every key was made from a `&str` in `RowKeys::of`"
            )]
            list.append(Value::str(key.clone()));
        }
        Value::array(list)
    }

    /// One row: the value `cell` gives for each column, under that column's
    /// key, asked in column order.
    ///
    /// The row is built whole before the caller keeps it. A cell that fails
    /// frees the part already built, through `NvsArray`'s own `Drop`.
    ///
    /// # Errors
    ///
    /// The first error `cell` gives.
    pub(super) fn row(
        &self,
        mut cell: impl FnMut(usize) -> Result<Value, Fault>,
    ) -> Result<NvsArray, Fault> {
        let mut one = NvsArray::with_capacity(self.0.len());
        for (index, key) in self.0.iter().enumerate() {
            one.set(key.clone(), cell(index)?);
        }
        Ok(one)
    }
}

/// A copy of a result's column descriptions, which a buffered read has beside the rows it takes
/// off the wire. `text` gives the bytes of the texts that one description copies.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s, before the first copy.
fn copied_columns<C: Clone>(
    columns: &[C],
    text: impl Fn(&C) -> usize,
    named: &str,
) -> Result<Vec<C>, Fault> {
    let bytes = columns.iter().fold(size_of_val(columns), |sum, column| {
        sum.saturating_add(text(column))
    });
    nvs_runtime::affordable(Some(bytes), named)?;
    Ok(columns.to_vec())
}

/// Every row of a buffered result, for all four drivers' `*_rows`.
///
/// `next` reads the driver's next row, and `cell` gives one column of it.
/// Each row is checked against the memory ceiling as it joins the result.
///
/// # Errors
///
/// The first error `next` or `cell` gives, and [`rows_fit`]'s.
fn collected_rows<R>(
    keys: &RowKeys,
    named: &str,
    mut next: impl FnMut() -> Result<Option<R>, Fault>,
    mut cell: impl FnMut(&mut R, usize) -> Result<Value, Fault>,
) -> Result<NvsArray, Fault> {
    let mut rows = NvsArray::new();
    while let Some(mut row) = next()? {
        let one = keys.row(|index| cell(&mut row, index))?;
        rows.append(Value::array(one));
        rows_fit(named)?;
    }
    Ok(rows)
}

/// [`queried_rows`] over the PostgreSQL driver: the extended-query stream,
/// `rule:core-classes/db-column-types`' decode of every row, and
/// `rule:observability/a-query-is-a-trace-event`'s span taken off the rows
/// before they are dropped.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused, and [`column_value`]'s
/// for a column whose value has no Novis representation.
pub(super) fn postgres_rows(
    postgres: &mut nvs_db::PgConn,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Answered, Option<crate::db::span::Taken>), Fault> {
    // Read before the statement borrows the connection, and once for the whole
    // result: a zone-less `TIMESTAMP` is decoded in the zone this
    // connection declared, and that is a property of the connection rather
    // than of the row.
    let zone = postgres.time_zone();
    let mut answered = postgres.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    // Taken before the first row: a `PgRows` lends its columns and its rows
    // out of one borrow, and the rows are read with it held mutably.
    let columns = copied_columns(answered.columns(), |column| column.name.len(), named)?;
    let described = described_columns(&columns);
    let keys = RowKeys::of(columns.iter().map(|column| column.name.as_str()));
    let failed = |refused: std::io::Error| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    };

    let rows = collected_rows(
        &keys,
        named,
        || answered.next_row().map_err(failed),
        |row, index| {
            let column = &columns[index];
            let body = row.column(index).map_err(failed)?;
            let scalar = column.scalar(body).map_err(failed)?;
            column_value(scalar, zone, named, &column.name)
        },
    )?;
    // After the drain, so the span carries the duration the caller waited and
    // the rows it actually got.
    let taken = watch.taken(answered.span());
    Ok((
        Answered {
            rows,
            columns: described,
        },
        taken,
    ))
}

/// A connection `nvs_db::mysql`'s statement path is written for, borrowed as
/// one thing.
///
/// **MariaDB is its own driver above the framing, not inside it.** `rule:core-classes/db-connection-is-named`
/// is emphatic that treating it as a MySQL flag is a design error, and
/// `nvs_db::maria` obeys that where it counts — its own targets, its own
/// authentication roster, its own `rule:core-classes/db-error` code table. What
/// it does not duplicate is
/// the wire: `nvs_db::MariaConn::query` is a two-line delegation into the same
/// `nvs_db::mysql::start_statement` that `nvs_db::MySqlConn::query` is, and it
/// hands back the same `nvs_db::MySqlRows`. So the only difference this module
/// can observe between the two on the send path is the *type of the borrow*,
/// and the three send members would otherwise each grow a second arm that
/// copies the first line for line.
///
/// An enum rather than a trait, for [`Transacting`]'s reason and no other: what
/// wants flattening is the call sites. Where the two drivers genuinely part —
/// MariaDB's `RETURNING`, which MySQL does not have — the arm belongs on the
/// connection in `nvs-db`, and nothing about it reaches here.
///
/// **`pub(crate)` because [`crate::queue`] sends over the same two drivers**, and
/// for [`QueryWatch`]'s reason: `rule:concurrency/enqueue-commits-with-your-write`'s members drive a result set themselves
/// rather than through this class's, so a second borrow-flattening enum over
/// there would be this one with the same two arms. It carries the three
/// transaction commands as well as the send, which [`Transacting`] also spells —
/// the two are not one type because that one covers PostgreSQL, whose arm the
/// queue's splits must not reach: a `Split` is what a driver *without* the
/// single-statement construct runs, and PostgreSQL runs the single statement
/// instead.
pub(crate) enum Framed<'a> {
    /// `rule:core-classes/db-one-api`'s two round trips as MySQL frames them.
    MySql(&'a mut nvs_db::MySqlConn),
    /// The same two, framed as MariaDB and authenticated by its own roster.
    MariaDb(&'a mut nvs_db::MariaConn),
}

impl Framed<'_> {
    /// The zone a zone-less `DATETIME` off this connection is read in, as
    /// seconds east of UTC (`rule:core-classes/db-column-types`).
    pub(crate) fn time_zone(&self) -> i32 {
        match self {
            Framed::MySql(mysql) => mysql.time_zone(),
            Framed::MariaDb(maria) => maria.time_zone(),
        }
    }

    /// `rule:core-classes/db-one-api`'s round trips for one statement, and the rows it answers
    /// with.
    ///
    /// # Errors
    ///
    /// As the driver's own `query`, which on both is
    /// `nvs_db::mysql::start_statement`'s.
    pub(crate) fn query(
        &mut self,
        sql: &str,
        params: &[Option<&[u8]>],
    ) -> std::io::Result<nvs_db::MySqlRows<'_>> {
        match self {
            Framed::MySql(mysql) => mysql.query(sql, params),
            Framed::MariaDb(maria) => maria.query(sql, params),
        }
    }

    /// `rule:core-classes/db-streaming`'s `queryEach`: the same statement [`Self::query`] sends, left
    /// open with its read state parked on the connection.
    ///
    /// The description the driver answers with is dropped here rather than
    /// returned, for the reason the PostgreSQL arm drops its own: the row loop
    /// reads it back off the connection per step, so nothing about it is copied
    /// into the walk. What it is *not* dropped for is a type — a definition is
    /// `mysql_common`'s `Column` and this crate does not depend on that crate, so
    /// a definition can be passed through here but not named in a signature.
    ///
    /// # Errors
    ///
    /// As the driver's own `stream`, which on both is `nvs_db::mysql`'s
    /// `open_result`.
    pub(crate) fn stream(&mut self, sql: &str, params: &[Option<&[u8]>]) -> std::io::Result<()> {
        match self {
            Framed::MySql(mysql) => mysql.stream(sql, params).map(|_| ()),
            Framed::MariaDb(maria) => maria.stream(sql, params).map(|_| ()),
        }
    }

    /// The next row of the parked walk, or `None` once it has ended.
    ///
    /// # Errors
    ///
    /// As the driver's own `stream_next_row`, which on both is `nvs_db::mysql`'s
    /// `next_row_of`.
    pub(crate) fn stream_next_row(&mut self) -> std::io::Result<Option<nvs_db::MySqlRow>> {
        match self {
            Framed::MySql(mysql) => mysql.stream_next_row(),
            Framed::MariaDb(maria) => maria.stream_next_row(),
        }
    }

    /// `rule:observability/a-query-is-a-trace-event`'s event for the parked walk, or `None` where
    /// there is none.
    pub(crate) fn stream_span(&self) -> Option<&nvs_db::QuerySpan> {
        match self {
            Framed::MySql(mysql) => mysql.stream_span(),
            Framed::MariaDb(maria) => maria.stream_span(),
        }
    }

    /// Names the `[db.<name>]` block the parked walk is running on — the driver
    /// cannot work it out for itself, which is [`name_span`]'s reason.
    pub(crate) fn name_stream_connection(&mut self, connection: &str) {
        match self {
            Framed::MySql(mysql) => mysql.name_stream_connection(connection),
            Framed::MariaDb(maria) => maria.name_stream_connection(connection),
        }
    }

    /// Drops the parked walk, draining whatever is left of its result set.
    pub(crate) fn end_stream(&mut self) {
        match self {
            Framed::MySql(mysql) => mysql.end_stream(),
            Framed::MariaDb(maria) => maria.end_stream(),
        }
    }

    /// The outermost transaction's `START TRANSACTION`, or the `SAVEPOINT` a
    /// nested one is.
    ///
    /// # Errors
    ///
    /// As the driver's own `begin`.
    pub(crate) fn begin(
        &mut self,
        isolation: Option<nvs_db::Isolation>,
        read_only: bool,
    ) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Framed::MySql(mysql) => mysql.begin(isolation, read_only),
            Framed::MariaDb(maria) => maria.begin(isolation, read_only),
        }
    }

    /// The outermost transaction's `COMMIT`, or the release that closes a nested
    /// level.
    ///
    /// # Errors
    ///
    /// As the driver's own `commit`.
    pub(crate) fn commit(&mut self) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Framed::MySql(mysql) => mysql.commit(),
            Framed::MariaDb(maria) => maria.commit(),
        }
    }

    /// The outermost transaction's `ROLLBACK`, or the undo of a nested level.
    ///
    /// # Errors
    ///
    /// As the driver's own `roll_back`.
    pub(crate) fn roll_back(&mut self) -> std::io::Result<nvs_db::QuerySpan> {
        match self {
            Framed::MySql(mysql) => mysql.roll_back(),
            Framed::MariaDb(maria) => maria.roll_back(),
        }
    }
}

/// [`queried_rows`] over the two drivers [`Framed`] covers:
/// `rule:core-classes/db-one-api`'s `COM_STMT_EXECUTE`, and
/// `rule:core-classes/db-column-types`' decode of the binary rows it answers
/// with.
///
/// **The row loop is [`collected_rows`], shared by all four drivers**, and what
/// stays here is the cell. A value is a `MyValue` read against its own
/// definition rather than a body the column decodes, and the two `Scalar` enums
/// are two sets of rows because MySQL has no `UUID` and no array type. So each
/// driver gives one closure for a cell, and nothing else differs.
///
/// **The query's trace event is the one thing the two do share**
/// (`rule:observability/a-query-is-a-trace-event`), down to the line: a
/// `MySqlRows` opens its own span exactly as a `PgRows` does, so the pair this
/// hands back is [`postgres_rows`]' pair and a trace reads across the two
/// drivers without a field being spelled twice.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused, [`mysql_column_value`]'s
/// for a column whose value has no Novis representation, and a [`Fault::fatal`]
/// for a row narrower than the definitions it was decoded against, which is a
/// `nvs-db` bug rather than a program's.
pub(super) fn mysql_rows(
    mut framed: Framed<'_>,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Answered, Option<crate::db::span::Taken>), Fault> {
    // As [`postgres_rows`], and the zone a zone-less value is read in is the
    // connection's on both drivers.
    let zone = framed.time_zone();
    let mut answered = framed.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    // Described before the first row, because the description is read out of a
    // shared borrow of the stream and the rows out of a mutable one — the same
    // ordering `postgres_rows` gets by cloning its columns, and here the clone
    // is needed anyway: `nvs_db::mysql::scalar` reads a value against the
    // definition it arrived under.
    let described = mysql_described_columns(
        &answered,
        named,
        &statement.block,
        source,
        statement.withholds_text(),
    )?;
    // A copy shares the texts of the definition, so it copies none of them.
    let columns = copied_columns(answered.columns(), |_| 0, named)?;
    let failed = |refused: std::io::Error| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    };
    // A label is bytes on this driver and text on the other, and a row's key
    // is UTF-8 on both, so a label that is not is refused here as it is in the
    // description above.
    let labels = columns
        .iter()
        .map(|column| nvs_db::mysql::label(column).map_err(failed))
        .collect::<Result<Vec<&str>, Fault>>()?;
    let keys = RowKeys::of(labels.iter().copied());

    let rows = collected_rows(
        &keys,
        named,
        || answered.next_row().map_err(failed),
        |row, index| {
            // Unreachable: `nvs-db` decodes one value per definition, so a row
            // is exactly as wide as the keys. It is a `fatal` rather than a
            // refusal because a narrower row is that crate disagreeing with
            // itself and not something a statement can ask for.
            let body = row.value(index).ok_or_else(|| {
                Fault::fatal(format!(
                    "{named}: the row has no column {index}, where the result set described {}",
                    columns.len()
                ))
            })?;
            let scalar = nvs_db::mysql::scalar(&columns[index], body).map_err(failed)?;
            mysql_column_value(scalar, zone, named, labels[index])
        },
    )?;
    // After the drain, as [`postgres_rows`]: the terminator is what freezes the
    // duration, and the rows counted are the ones that came back.
    let taken = watch.taken(answered.span());
    Ok((
        Answered {
            rows,
            columns: described,
        },
        taken,
    ))
}

/// [`queried_rows`] over the SQL Server driver: `rule:core-classes/db-one-api`'s
/// `sp_prepexec`, and `rule:core-classes/db-column-types`' decode of the token
/// stream it answers with.
///
/// **[`mysql_rows`]' shape a third time**, over the same [`collected_rows`].
/// What differs here is smaller than what differs between the other two: a
/// value is the row's own octets read
/// against the column `COLMETADATA` described, which is `nvs_db::tds::scalar`'s
/// reading rather than this module's, and a label is a `String` because TDS
/// carries it as UCS-2 and the driver has already decoded it — so the key is
/// that text's octets and no lossy decode stands between the two.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused, [`tds_column_value`]'s
/// for a column whose value has no Novis representation, and a [`Fault::fatal`]
/// for a row narrower than the columns it was decoded against, which is a
/// `nvs-db` bug rather than a program's.
pub(super) fn tds_rows(
    tds: &mut nvs_db::TdsConn,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Answered, Option<crate::db::span::Taken>), Fault> {
    // As the other two drivers, and the declared zone is a property of the
    // connection on all three. What is this driver's own is that no server was
    // told: `nvs_db::tds::TdsTarget::time_zone` owns why SQL Server has nowhere
    // to be.
    let zone = tds.time_zone();
    let mut answered = tds.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    // Cloned before the first row, for [`postgres_rows`]' reason: the columns
    // are lent out of a shared borrow and the rows out of a mutable one.
    let columns = copied_columns(answered.columns(), |column| column.name.len(), named)?;
    let described = tds_described_columns(&answered);
    let keys = RowKeys::of(columns.iter().map(|column| column.name.as_str()));
    let failed = |refused: std::io::Error| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    };

    let rows = collected_rows(
        &keys,
        named,
        || answered.next_row().map_err(failed),
        |row, index| {
            // Unreachable and fatal for [`mysql_rows`]' reason: `nvs-db` reads
            // one value per described column, so a row is exactly as wide as
            // the keys.
            let body = row.column(index).ok_or_else(|| {
                Fault::fatal(format!(
                    "{named}: the row has no column {index}, where the result set described {}",
                    columns.len()
                ))
            })?;
            let column = &columns[index];
            let scalar = nvs_db::tds::scalar(column, body).map_err(failed)?;
            tds_column_value(scalar, zone, named, &column.name)
        },
    )?;
    // After the drain, as the other two: the `DONE` token is what freezes the
    // duration and the count the span carries.
    let taken = watch.taken(answered.span());
    Ok((
        Answered {
            rows,
            columns: described,
        },
        taken,
    ))
}

/// `execute` over the PostgreSQL driver: the same stream [`postgres_rows`]
/// drains, read for its counts rather than its rows.
///
/// **The rows are drained and discarded, not skipped.** `execute` answers a
/// `Db\Write` (`rule:core-classes/db-statement-members`) and has no way to hand
/// a `RETURNING` clause's rows back, and the completion tag that carries the
/// affected count is on the far side of them — so a member that walked away
/// would leave the connection mid-stream and would have no count to answer
/// with either.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused.
pub(super) fn postgres_write(
    postgres: &mut nvs_db::PgConn,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Written, Option<crate::db::span::Taken>), Fault> {
    let mut answered = postgres.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    while answered
        .next_row()
        .map_err(|refused| {
            statement_failure(
                named,
                &statement.block,
                source,
                statement.withholds_text(),
                &refused,
            )
        })?
        .is_some()
    {}

    let written = Written {
        changed: answered.affected(),
        last_id: answered.last_id(),
    };
    // The query trace event is a *statement's*, not a reader's
    // (`rule:observability/a-query-is-a-trace-event`): a write files one on the
    // same terms as `query`, carrying the affected count `finished` froze on
    // the span above.
    let taken = watch.taken(answered.span());
    Ok((written, taken))
}

/// `execute` over the MySQL driver: [`postgres_write`]'s shape, and the
/// `Db\Write`'s two counts read out of the status packet rather than out of a
/// completion tag.
///
/// **`lastId` is where the two drivers differ and `Db\Write` does not.** MySQL
/// carries the key in the status packet, and [`nvs_db::MySqlRows::last_id`]
/// answers the `AUTO_INCREMENT` value the statement generated and `None` where
/// it generated none — the driver holds the absence the protocol reported, so
/// nothing is mapped a second time here. PostgreSQL reaches the same answer by
/// having no `RETURNING` id to read at all.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused.
pub(super) fn mysql_write(
    mut framed: Framed<'_>,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Written, Option<crate::db::span::Taken>), Fault> {
    let mut answered = framed.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    // A write answers no result set, but a `CALL` does — and draining is what
    // ends the statement on this driver, as [`postgres_write`]'s does there.
    while answered
        .next_row()
        .map_err(|refused| {
            statement_failure(
                named,
                &statement.block,
                source,
                statement.withholds_text(),
                &refused,
            )
        })?
        .is_some()
    {}

    let written = Written {
        changed: answered.affected(),
        last_id: answered.last_id(),
    };
    let taken = watch.taken(answered.span());
    Ok((written, taken))
}

/// `execute` over the SQL Server driver: the statement [`tds_rows`] sends, read
/// for its count rather than for its rows.
///
/// **`lastId` is `null` on this driver and it is an answer, not a gap.** SQL
/// Server puts no generated key in the token stream at all — `SCOPE_IDENTITY()`
/// is a statement a caller writes — which is why `nvs_db::tds::TdsRows` has no
/// `last_id` for this function to have missed, and `Db\Write`'s field is
/// `?uint` for the same absence PostgreSQL has.
///
/// **The rows are drained and discarded** for [`postgres_write`]'s reason, and
/// this backend adds one of its own: `nvs_db::tds::TdsRows::affected` answers
/// `None` until the stream has ended, because the count rides the `DONE` token
/// behind the last row rather than arriving in front of it.
///
/// # Errors
///
/// [`statement_failure`] for anything the server refused.
/// [`queried_rows`] over the SQLite driver: the statement off the blocking pool,
/// the rows already in hand, and `rule:observability/a-query-is-a-trace-event`'s
/// span opened here rather than by the driver.
///
/// **The span is this module's on this backend alone**, for `executeMany`'s
/// reason: `nvs_db::SqliteRows` lends none out, there being no round trip for a
/// driver-side one to time. What it does time is the handoff to
/// `nvs_host::blocking` and back, which is this driver's whole cost and the only
/// thing that event could usefully report about it.
///
/// **A cell arrives as the class it was stored in** and not as the declared
/// type `rule:core-classes/db-column-types` reads it as —
/// [`sqlite_column_value`] owns that split, and the column's own [`COLUMN`]
/// carries the declared answer beside the value so a typed reader can make it.
///
/// # Errors
///
/// [`statement_failure`] for anything SQLite refused, and a [`Fault::fatal`] for
/// a row narrower than the columns the statement described.
pub(super) fn sqlite_rows(
    sqlite: &mut nvs_db::SqliteConn,
    statement: &Statement,
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Answered, Option<crate::db::span::Taken>), Fault> {
    let mut span = nvs_db::QuerySpan::opened(nvs_db::Driver::Sqlite, &statement.sql);
    if let Some(name) = statement.block.as_text() {
        span.name(name);
    }
    // Read before the statement borrows the connection, and once for the whole
    // result — [`postgres_rows`]' reason: a zone-less `DATETIME` is decoded
    // in the zone this connection declared, which is a property of the
    // connection rather than of the row.
    let zone = sqlite.time_zone();
    let mut answered = sqlite
        .query(&statement.sql, statement.binds.take_sqlite())
        .map_err(|refused| {
            statement_failure(
                named,
                &statement.block,
                source,
                statement.withholds_text(),
                &refused,
            )
        })?;
    // Cloned before the first row, for [`postgres_rows`]' reason: the columns
    // are lent out of a shared borrow and the rows out of a mutable one.
    let columns = copied_columns(
        answered.columns(),
        |column| column.name.len() + column.declared.as_ref().map_or(0, String::len),
        named,
    )?;
    let described = sqlite_described_columns(&columns);
    let keys = RowKeys::of(columns.iter().map(|column| column.name.as_str()));

    let rows = collected_rows(
        &keys,
        named,
        || {
            let Some(row) = answered.next_row() else {
                return Ok(None);
            };
            // Unreachable and fatal for [`tds_rows`]' reason: `nvs-db` steps
            // one value per described column, so a row is exactly as wide as
            // the description. Asked of the whole row rather than per cell
            // because the cells are *moved* into the result below — the owned
            // buffer a `TEXT` or `BLOB` came back in becomes the Novis value's,
            // which is the one copy this driver's materialized rows do not have
            // to pay twice.
            if row.len() != columns.len() {
                return Err(Fault::fatal(format!(
                    "{named}: the row holds {} column(s), where the result set described {}",
                    row.len(),
                    columns.len()
                )));
            }
            span.row();
            Ok(Some(row))
        },
        |row, index| {
            let cell = std::mem::replace(&mut row[index], nvs_db::SqliteValue::Null);
            sqlite_column_value(&columns[index], cell, zone, named)
        },
    )?;
    // No affected count on a read: `nvs_db::SqliteRows::affected` answers what
    // the last data-changing statement on this *connection* reported, which is
    // SQLite's own rule and belongs to [`sqlite_write`] alone.
    span.finished(None);
    let taken = watch.taken(&span);
    Ok((
        Answered {
            rows,
            columns: described,
        },
        taken,
    ))
}

/// `execute` over the SQLite driver: the same statement [`sqlite_rows`] runs,
/// read for its counts rather than its cells.
///
/// **`changed` is present for every statement this driver runs.** Its absent
/// case is a command tag that carries no count, and SQLite sends no tag at all:
/// a statement whose kind counts nothing cannot be told apart here from one
/// that changed no rows, so both report `0` and neither reports an absence.
/// That is what makes `Core\Db\Write::changed` answer on this driver exactly
/// what `affected` folds, where PostgreSQL keeps the two apart. `lastId` does
/// keep an absence: `nvs_db::SqliteRows::last_insert_id` answers `None` for a
/// statement that inserted no row, and that module's doc § *Which statement
/// inserted a row* is where the mechanism and its per-row cost are argued.
///
/// The count is the statement's own rather than the connection's, which is
/// `nvs_db::SqliteRows::affected`'s work and its doc's to argue:
/// `sqlite3_changes` describes the last data-changing statement on the
/// connection, and `sqlite3_total_changes` moving is what tells this
/// statement's rows from an earlier statement's.
///
/// # Errors
///
/// [`statement_failure`] for anything SQLite refused.
pub(super) fn sqlite_write(
    sqlite: &mut nvs_db::SqliteConn,
    statement: &Statement,
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Written, Option<crate::db::span::Taken>), Fault> {
    let mut span = nvs_db::QuerySpan::opened(nvs_db::Driver::Sqlite, &statement.sql);
    if let Some(name) = statement.block.as_text() {
        span.name(name);
    }
    let mut answered = sqlite
        .query(&statement.sql, statement.binds.take_sqlite())
        .map_err(|refused| {
            statement_failure(
                named,
                &statement.block,
                source,
                statement.withholds_text(),
                &refused,
            )
        })?;
    // Drained rather than skipped, for [`postgres_write`]'s reason: `execute`
    // has no way to hand a `RETURNING` clause's rows back, and the result
    // set is what holds the connection until it is done with.
    while answered.next_row().is_some() {}

    let written = Written {
        changed: Some(answered.affected()),
        // A key below zero is no `?uint`, so a row written with one carries no
        // key rather than a number that wrapped around. An absent key is the
        // driver's own `None` and is not spelled `0` here: `0` is a rowid a row
        // can be written with, and `lastId` holds it.
        last_id: answered
            .last_insert_id()
            .and_then(|id| u64::try_from(id).ok()),
    };
    span.finished(written.changed);
    let taken = watch.taken(&span);
    Ok((written, taken))
}

/// One [`COLUMN`] per column a SQLite statement described.
///
/// [`described_columns`]' third sibling, and the one whose type is not a code a
/// server sent: `nvs_db::SqliteColumn::column_type` keys
/// `rule:core-classes/db-column-types`' map off the schema's *declared* name,
/// and that method's own doc is where the map and its three refusals are
/// argued.
pub(super) fn sqlite_described_columns(columns: &[nvs_db::SqliteColumn]) -> NvsArray {
    let mut described = NvsArray::new();
    for column in columns {
        described.append(crate::instance::build(
            &COLUMN,
            [
                Value::text(&column.name),
                column_type_value(column.column_type()),
                // As [`described_columns`]: the type map's own answer, and
                // [`COLUMN_NULLABLE_DOC`] is where it is written down. SQLite
                // describes no nullability at all on a stepped statement, so
                // there is not even a narrower server flag to sit beside it.
                Value::bool(true),
            ],
        ));
    }
    described
}

/// One stepped cell as `rule:core-classes/db-column-types`'s
/// value for the type its column was **declared** — the storage class it
/// arrived in wherever that declaration names something SQLite can hold, and a
/// `Core\Time`, a `Core\Uuid`, a `decimal` or a `bool` where it does not.
///
/// **The declaration and not the cell, and that is the rule's sentence for this
/// backend rather than a preference.** The other four drivers read a type code
/// the server sent and the encoding follows from it, so a `date` column can only
/// arrive as a date. SQLite stores five classes whatever the column was declared
/// as, so `'2026-09-03'` in a column declared `date` is text and `20260903` in
/// the same column is an integer — and the rule answers that with "mapping keys
/// off the *declared* column type and throws on a value that does not parse",
/// which is the schema's word deciding and the cell either agreeing or being a
/// mistake. The five arms below are the whole of "agreeing"; everything else in
/// a converting column is [`unparsed_column`].
///
/// **So the *natural* type of a SQLite column is the map's, exactly as it is on
/// the other four**, and that is what makes this the only edit the map needed:
/// `get`, `toArray`, all eleven of [`ROW`]'s typed readers, `queryAs<T>` and
/// [`converted`] read the value this built and none of them learns that SQLite
/// exists. A reader that parsed text on request instead would be the rule's
/// *conversion* on request doing its *map*'s job — it would loosen `->date()`
/// on the four drivers that have a real `DATE`, and it could not reach a
/// `DATETIME` at all, the eleven typed readers having no member for one.
///
/// **A `DECIMAL` accepts a `REAL`, which is the one place this loses precision
/// and it is lost before the read.** A column declared `decimal(10,2)` has
/// NUMERIC affinity, so SQLite converts the `TEXT` `nvs_db::sqlite::encode`
/// binds into a `REAL` on the way in; refusing one here would mean no `decimal`
/// column on this backend ever reads back. The shortest round-trip rendering is
/// therefore the honest answer for what is actually stored, and
/// `rule:types/decimal` is not weakened
/// by it — the value crossed binary floating point in the *engine*, and reading
/// it back as a `float` would only hide that.
///
/// `zone` is the connection's declared zone, for a zone-less `DATETIME`; it
/// is [`postgres_rows`]' `zone` and read once for the same reason.
///
/// It still allocates nothing a value does not already own on the arms that do
/// not convert: the two owned ones move their buffer into the Novis string or
/// bytes rather than copying it a second time.
///
/// # Errors
///
/// [`unparsed_column`] for a cell the column's declaration does not describe.
pub(super) fn sqlite_column_value(
    column: &nvs_db::SqliteColumn,
    cell: nvs_db::SqliteValue,
    zone: i32,
    named: &str,
) -> Result<Value, Fault> {
    use nvs_db::{ColumnType, SqliteValue};

    // A SQL NULL reads back as `null` whatever the column was declared, so
    // the map below never has one to refuse.
    if matches!(cell, SqliteValue::Null) {
        return Ok(Value::null());
    }
    let declared = column.column_type();
    let want = match declared {
        ColumnType::Date => "a date",
        ColumnType::Time => "a time of day",
        ColumnType::DateTime => "a date and time",
        ColumnType::Instant => "a date and time with an offset",
        ColumnType::Uuid => "a UUID",
        ColumnType::Decimal => "a number",
        ColumnType::Bool => "`0` or `1`",
        // `Int`, `Float`, `Text`, `Bytes` and `Other` are storage classes
        // SQLite has, so the cell is already the type map's answer — and this
        // map never answers `Uint` or `Json`, which
        // `nvs_db::SqliteColumn::column_type` argues in full.
        _ => return Ok(sqlite_stored_value(cell)),
    };
    let built = match (declared, &cell) {
        (ColumnType::Date, SqliteValue::Text(text)) => crate::time::date_of_text(text),
        (ColumnType::Time, SqliteValue::Text(text)) => crate::time::time_of_day_of_text(text),
        (ColumnType::DateTime, SqliteValue::Text(text)) => {
            crate::time::datetime_of_text(text, zone)
        }
        (ColumnType::Instant, SqliteValue::Text(text)) => crate::time::instant_of_text(text),
        (ColumnType::Uuid, SqliteValue::Text(text)) => crate::uuid::of_text(text),
        (ColumnType::Decimal, SqliteValue::Text(text)) => {
            nvs_runtime::Decimal::parse(text).map(Value::decimal)
        }
        (ColumnType::Decimal, SqliteValue::Int(int)) => {
            nvs_runtime::Decimal::parse(&int.to_string()).map(Value::decimal)
        }
        (ColumnType::Decimal, SqliteValue::Real(real)) => {
            nvs_runtime::Decimal::parse(&real.to_string()).map(Value::decimal)
        }
        // `rule:core-classes/db-column-types`' `bool` conversion, said where the
        // declared-type map has to say it: `0` and `1` are the
        // whole of what a flag column holds, and a stored `7` throws rather
        // than reading as PHP's `true`. [`requested_bool`] is the same rule on
        // the *request* side and the two agree by construction.
        (ColumnType::Bool, SqliteValue::Int(0)) => Some(Value::bool(false)),
        (ColumnType::Bool, SqliteValue::Int(1)) => Some(Value::bool(true)),
        _ => None,
    };
    built.ok_or_else(|| unparsed_column(named, column, &cell, want))
}

/// One cell as the Novis value of the storage class it arrived in —
/// `rule:core-classes/db-column-types`' answer for every column whose declared
/// type names something SQLite holds natively, and [`sqlite_column_value`]'s
/// non-converting half.
pub(super) fn sqlite_stored_value(cell: nvs_db::SqliteValue) -> Value {
    match cell {
        nvs_db::SqliteValue::Null => Value::null(),
        nvs_db::SqliteValue::Int(int) => Value::int(int),
        nvs_db::SqliteValue::Real(real) => Value::float(real),
        nvs_db::SqliteValue::Text(text) => Value::text(&text),
        nvs_db::SqliteValue::Blob(bytes) => Value::bytes(NvsStr::new(&bytes)),
    }
}

/// `rule:core-classes/db-column-types`' SQLite throw: the column's declaration
/// says what its values are, and this cell is not one.
///
/// [`unrepresentable_column`]'s twin, and the division is which side wrote the
/// value — that one is a reading the server rendered correctly and no
/// `Core\Time` type has, this one is a cell the schema's own word does not
/// describe. Both are a [`Fault::thrown`] rather than a `Db\DbError`, because
/// neither is anything a driver reported: the statement succeeded and the
/// decode is this crate's.
///
/// The cell is quoted, bounded by [`sqlite_storage_class`], because the column
/// is what the program has to go and fix.
pub(super) fn unparsed_column(
    named: &str,
    column: &nvs_db::SqliteColumn,
    cell: &nvs_db::SqliteValue,
    want: &str,
) -> Fault {
    Fault::thrown(format!(
        "{named}: the column `{}` is declared `{}` and contains {}, which is not {want}. A SQLite \
         value is read as the type its column declares, and a value that does not parse throws an error",
        nvs_runtime::quoted(&column.name),
        // Always present: a column with no declared type describes as
        // `ColumnType::Other`, which never reaches this throw.
        nvs_runtime::quoted(column.declared.as_deref().unwrap_or("an expression")),
        sqlite_storage_class(cell)
    ))
}

/// What a cell holds, for [`unparsed_column`]'s sentence: its storage class,
/// and the value itself where that is short enough to be worth reading.
///
/// Bounded at 40 characters because a column is program data and a message is a
/// log line — [`crate::uuid`]'s `shown` is the same bound for the same reason.
pub(super) fn sqlite_storage_class(cell: &nvs_db::SqliteValue) -> String {
    match cell {
        nvs_db::SqliteValue::Null => "SQL `NULL`".to_owned(),
        nvs_db::SqliteValue::Int(int) => format!("the `INTEGER` {int}"),
        nvs_db::SqliteValue::Real(real) => format!("the `REAL` {real}"),
        nvs_db::SqliteValue::Text(text) => {
            let shown: String = text.chars().take(40).collect();
            if shown.len() == text.len() {
                format!("the `TEXT` \"{shown}\"")
            } else {
                format!("the `TEXT` \"{shown}…\"")
            }
        }
        nvs_db::SqliteValue::Blob(bytes) => format!("a `BLOB` of {} byte(s)", bytes.len()),
    }
}

pub(super) fn tds_write(
    tds: &mut nvs_db::TdsConn,
    statement: &Statement,
    sending: &[Option<&[u8]>],
    source: Option<&str>,
    watch: QueryWatch,
    named: &str,
) -> Result<(Written, Option<crate::db::span::Taken>), Fault> {
    let mut answered = tds.query(&statement.sql, sending).map_err(|refused| {
        statement_failure(
            named,
            &statement.block,
            source,
            statement.withholds_text(),
            &refused,
        )
    })?;
    name_span(&mut answered, statement.block.as_text());
    while answered
        .next_row()
        .map_err(|refused| {
            statement_failure(
                named,
                &statement.block,
                source,
                statement.withholds_text(),
                &refused,
            )
        })?
        .is_some()
    {}

    let written = Written::keyless(answered.affected());
    let taken = watch.taken(answered.span());
    Ok((written, taken))
}

nvs_runtime::nvs_helper! {
    /// `Core\Db\Connection::queryAs<T>(string $sql, array<mixed> $params):
    /// Db\Rows<T>` — `rule:core-classes/db-statement-members`'s statement over the hydrating
    /// result.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument** —
    /// the class, whether it was written as `array<...>` of one, and an inline
    /// shape's wire contract — not values, and the receiver is argument 3:
    /// `crate::registry::WRITTEN_CLASS_MEMBERS` owns that ABI and this is its
    /// first *instance* member. So the arity here is three more than `query`'s,
    /// which is otherwise the same call.
    ///
    /// **The statement is [`queried_rows`], unchanged**:
    /// `rule:core-classes/db-statement-members` gives `query` and this member
    /// one signature and one binding rule, so what differs is the
    /// class the result carries and nothing on the wire. That class goes into
    /// [`ROWS_CLASS_SLOT`] and is read only when a row is handed out, so a
    /// caller that just counts pays for no construction.
    ///
    /// **The construction is [`hydrate`]'s**, reached through [`row_object`]
    /// when `all`, `first` or a `foreach` asks for a row — so this body's own
    /// refusals are the two that are about the *call site* rather than about a
    /// row, and they are raised before the statement goes out.
    fn nvs_core_db_connection_query_as(ctx, args: [8]) {
        // Unreachable from source, exactly as `Core\Json::decodeAs`'s own
        // reading of these two slots is: `nvs_ir::lower` writes the descriptor
        // and the flag out of the type argument at the call site, and a call
        // naming none is `E0442` before any of this runs.
        if args[0].as_class_desc().is_none() {
            return Err(Fault::fatal(format!(
                "internal error: `{QUERY_AS}` was called with no class in argument 0"
            )));
        }
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(format!(
            "internal error: `{QUERY_AS}` was called with no list flag in argument 1"
        )))?;
        // Refused before the statement goes out, because it cannot mean
        // anything downstream: `Core\Json::decodeAs`'s list form is a document
        // that *is* a JSON array, and a result set is already one row per row.
        // The check runs here, at run time.
        if list {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{QUERY_AS}: `array<...>` is not a type argument this member takes — a result \
                     set is already one `{ROWS_NAME}` of one row each, so write \
                     `queryAs<Person>(…)` and read the list off the result"
                ),
            ));
        }
        // The receiver and the two value parameters, past the block of three
        // `WRITTEN_CLASS_MEMBERS` puts ahead of everything, and the call site id
        // `QUERY_SITE_MEMBERS` puts last.
        let answered = queried_rows(ctx, &args[3..], "queryAs", QUERY_AS, args[7])?;
        // `args[0]` carries no reference — a descriptor rides in the payload
        // half of an otherwise-`null` value — so the slot takes it as it is.
        Ok(crate::instance::build(
            &ROWS,
            [
                Value::array(answered.rows),
                args[0],
                Value::array(answered.columns),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Db\Connection::execute(string $sql, array<mixed> $params):
    /// Db\Write` — `rule:core-classes/db-statement-members`'s counting half of the same statement path.
    ///
    /// **The difference from [`nvs_core_db_connection_query`] is what becomes
    /// of the rows, and nothing else.** The statement goes out the same way,
    /// through the same [`statement_of`], because that rule gives the two
    /// members one signature and one binding rule — so `execute` is not a
    /// second, weaker path a caller could reach a difference through.
    ///
    /// **The rows are read to the end and dropped**, which is not a waste: a
    /// PostgreSQL statement is a stream either way, ending it is what returns
    /// the connection to idle, and `lastId` is taken as each row goes past
    /// ([`nvs_db::PgRows::last_id`]) — so the drain is also what finds it.
    /// Nothing is decoded, so an `insert … returning` costs no column work at
    /// all here, which is the one thing this member does differently with the
    /// same stream `query` reads.
    ///
    /// **Both counts come off `CommandComplete`**, so neither exists until that
    /// stream has ended, and the pair is `Db\Write`'s own: `affected` folds a
    /// command whose tag carries no count at all — a `create table` — to `0`,
    /// and `changed` keeps the absence, which is the only thing the two say
    /// differently on this driver.
    fn nvs_core_db_connection_execute(ctx, args: [5]) {
        let statement = statement_of(ctx, args, "execute", EXECUTE)?.at(args[4]);
        // As `query`'s, and read at the same point for the same reason.
        let deadline = statement_deadline(args, EXECUTE)?;
        // As `query`, and for the reason given there: a refusal names the
        // caller's own text rather than the rewrite of it that reached the wire.
        let source = args[1].as_text();
        let sending: Vec<Option<&[u8]>> = statement.binds.wire();
        // As `query`, and for the reason [`QueryWatch`] gives. The call site id
        // is the last argument, as `query`'s is.
        let watch = QueryWatch::of(ctx, &statement.block).at(args[4]);
        // Branched as [`queried_rows`] is, and the arms hand the event back for
        // the same borrow reason: the rows hold the connection, which holds the
        // context the span is filed on.
        let wrote = match bound_connection(ctx, statement.key, EXECUTE, deadline)? {
            nvs_db::Connection::Postgres(postgres) => {
                postgres_write(postgres, &statement, &sending, source, watch, EXECUTE)
            }
            nvs_db::Connection::MySql(mysql) => {
                mysql_write(Framed::MySql(mysql), &statement, &sending, source, watch, EXECUTE)
            }
            nvs_db::Connection::MariaDb(maria) => mysql_write(
                Framed::MariaDb(maria),
                &statement,
                &sending,
                source,
                watch,
                EXECUTE,
            ),
            nvs_db::Connection::SqlServer(tds) => {
                tds_write(tds, &statement, &sending, source, watch, EXECUTE)
            }
            // As `query`'s: this arm's parameters are [`Binds::take_sqlite`]'s and
            // `sending` is not what it reads.
            nvs_db::Connection::Sqlite(sqlite) => {
                sqlite_write(sqlite, &statement, source, watch, EXECUTE)
            }
        };
        let (written, taken) = settled(ctx, statement.key, wrote)?;
        watch.file(ctx, taken);
        Ok(write_object(&written))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Db\Connection::executeMany(string $sql, array<array<mixed>> $sets):
    /// uint` — `rule:core-classes/db-statement-members`'s batch, and the reason
    /// `rule:core-classes/db-one-api` needs no `Statement` object at all.
    ///
    /// **This is the member a `prepare` handle would have existed for.** The
    /// handle is gone because the per-connection cache already buys what it
    /// bought, and the batch is the one case that would otherwise still want
    /// one — so a loop of `execute` calls and this member differ in round
    /// trips and in nothing else a caller can see.
    ///
    /// **Every set is bound by [`statement_of`], and they must agree**; that
    /// rule and why it is checked on the rewritten text rather than on a count
    /// are [`batch_of`]'s.
    ///
    /// **The batch opens and files `rule:observability/a-query-is-a-trace-event`'s span itself**, which is the
    /// one thing it does that `execute` leaves to the driver.
    /// Every driver's `execute_many` answers with a count and lends no row
    /// handle out, so there is no handle a driver-built span could ride on and
    /// be read off afterwards — the span is opened here, around the same round
    /// trips, and finished with the batch's sum as its affected count and no
    /// rows at all, which is what a batch contributes to a trace.
    /// `nvs_db::QuerySpan` owns the field set and why a bound value is not in
    /// it, and `Ctx::record_query` owns why what crosses is a rendering.
    ///
    /// **What it answers is a `uint` and not a [`WRITE`].** The batch answers
    /// a sum, because `changed` and `lastId` would each have to pick one
    /// execution to be about — and the sum is what a caller writing the loop by
    /// hand would have accumulated anyway. The batch is also **not** a
    /// transaction: a failure part way through leaves the writes before it
    /// standing and the sets after it still attempted, and `runTransaction` is the
    /// member that asks for all or nothing. The drivers reach that one
    /// observable from opposite ends of their protocols — a `Sync` per execution
    /// on PostgreSQL, a command per execution on MySQL, an `sp_execute` per set
    /// against one `sp_prepexec` on SQL Server — and each `execute_many`'s own
    /// doc argues its half.
    fn nvs_core_db_connection_execute_many(ctx, args: [5]) {
        let batch = batch_of(ctx, args, "executeMany", EXECUTE_MANY)?;
        // The member's `timeout` bounds the *batch*, which is what a caller
        // asked to bound: the sets are one statement run N times over one
        // connection, and there is no per-set answer for a per-set clock to
        // belong to.
        let deadline = statement_deadline(args, EXECUTE_MANY)?;
        // Two hops rather than one: the driver borrows each set as a slice, so
        // the per-set `Vec` has to outlive the slice taken of it.
        nvs_runtime::affordable(Some(Binds::views_len(&batch.binds)), EXECUTE_MANY)?;
        let sending: Vec<Vec<Option<&[u8]>>> = batch.binds.iter().map(Binds::wire).collect();
        let sets: Vec<&[Option<&[u8]>]> = sending.iter().map(Vec::as_slice).collect();

        // As `execute`, and for the reason [`QueryWatch`] gives, with the call
        // site id from the last argument.
        let watch = QueryWatch::of(ctx, &batch.block).at(args[4]);
        let connection = bound_connection(ctx, batch.key, EXECUTE_MANY, deadline)?;
        let driver = connection.driver();
        // The query span, opened where the driver opens `execute`'s: after the
        // connection is in hand, so the duration is the statement's wait and
        // not the pool's. It carries the rewritten text, which is what reaches
        // the wire and what a driver-opened span would have been handed, and the
        // connection's own driver, so a trace reads the batch beside the
        // statements around it rather than as PostgreSQL's whatever ran it.
        let mut span = nvs_db::QuerySpan::opened(driver, &batch.sql);
        // One statement over many parameter sets, so the batch has exactly the
        // one text to name and it is the caller's, as `execute`'s is. What the
        // two drivers do with the sets differs and what a caller observes does
        // not — `nvs_db::mysql`'s own `execute_many` is where that is argued.
        let written = match connection {
            nvs_db::Connection::Postgres(postgres) => postgres.execute_many(&batch.sql, &sets),
            nvs_db::Connection::MySql(mysql) => mysql.execute_many(&batch.sql, &sets),
            // Not through [`Framed`]: that seam exists to stop a *body* being
            // written twice, and this arm is the whole body.
            // `rule:core-classes/db-statement-members` runs N executions on
            // both drivers, and `nvs_db::mysql::execute_many` is the one that
            // runs them.
            nvs_db::Connection::MariaDb(maria) => maria.execute_many(&batch.sql, &sets),
            // The one driver whose batch costs no request shape of its own:
            // the statement cache makes the first set an `sp_prepexec` and
            // every set after it an `sp_execute`, so `nvs_db::tds::execute_many`
            // is the loop and nothing below it changed for this member.
            nvs_db::Connection::SqlServer(tds) => tds.execute_many(&batch.sql, &sets),
            // The one driver whose whole loop is a single handoff off the core
            // rather than N round trips, so its sets are handed over owned and
            // all at once — `nvs_db::SqliteConn::execute_many` is where that is
            // argued, and a batch is no more a transaction there than it is
            // on the other four.
            nvs_db::Connection::Sqlite(sqlite) => sqlite.execute_many(
                &batch.sql,
                batch.binds.iter().map(Binds::take_sqlite).collect(),
            ),
        }
        .map_err(|refused| {
            statement_failure(
                EXECUTE_MANY,
                &batch.block,
                args[1].as_text(),
                !super::bind::plain_binds(args[4]),
                &refused,
            )
        });
        let written = settled(ctx, batch.key, written)?;
        // The member's sum is the batch's affected count, and the span's rows
        // stay at zero: nothing was handed back, and a batch that inserted a
        // thousand rows reporting a thousand rows *returned* would read as a
        // select.
        span.finished(Some(written));
        file_span(ctx, watch, &batch.block, span);
        Ok(Value::uint(written))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drops the one reference [`sqlite_column_value`] handed back, which every
    /// case below owns exactly as a member's caller would.
    fn released(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the reference released here is the one this frame was \
                      handed, and nothing else holds the instance"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// `rule:core-classes/db-statement-members`'s `{ timeout?: Duration }`, over
    /// the three links that make it a bound rather than an option that parses:
    /// the duration becomes an instant, the instant reaches the socket, and a
    /// socket that gave up on it becomes a throw.
    ///
    /// **The middle link is the claim, and it is asserted on a real socket.**
    /// `nvs_host::net::Deadline` is the trait every driver's `Wire::set_deadline`
    /// forwards through, and `nvs_db::Connection::set_deadline` — what
    /// [`bound_connection`] calls — is five arms of exactly that call. This crate
    /// cannot build an `nvs_db::Connection` at all (the playbook's own bullet
    /// owns why), so what is pinned here is the seam the member files the
    /// deadline *on*, read back off the stream and then made to expire. The
    /// live-server half is `bun nv db-matrix`'s.
    ///
    /// The read runs off a core, where the bound is the poll's own timeout, so
    /// this needs neither a scheduler nor a reactor — `nvs_host::net`'s
    /// `a_read_off_a_core_is_bounded_by_the_same_deadline` is the same shape one
    /// crate down.
    // covers: Core\Db\Connection::execute
    #[test]
    fn a_statement_timeout_reaches_the_socket_and_throws_on_expiry() {
        // 1. The `timeout` option becomes the instant the statement must answer by.
        let named = crate::time::duration_of(50_000_000);
        let asked = [Value::null(), Value::null(), Value::null(), named];
        let deadline = statement_deadline(&asked, QUERY)
            .expect("a positive `timeout` is a deadline")
            .expect("a `timeout` that was written is not an absent one");
        assert!(
            deadline > std::time::Instant::now(),
            "a 50ms `timeout` produced a deadline that had already passed"
        );
        released(named);

        // The absence is the absence, so a statement that named none lifts
        // whatever the statement before it on this connection named.
        let silent = [Value::null(), Value::null(), Value::null(), Value::null()];
        assert!(
            statement_deadline(&silent, QUERY)
                .expect("an omitted `timeout` is not a refusal")
                .is_none(),
            "an omitted `timeout` produced a bound"
        );

        // And a zero is refused rather than read as "unbounded", which is the
        // spelling `rule:http-server/no-spelling-for-an-unbounded-wait` does not have.
        let zero = crate::time::duration_of(0);
        let refused = [Value::null(), Value::null(), Value::null(), zero];
        assert!(
            matches!(statement_deadline(&refused, QUERY), Err(Fault::Thrown(..))),
            "a zero `timeout` was accepted as a bound"
        );
        released(zero);

        // 2. The instant reaches the socket, through the trait the drivers
        //    forward it through.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let address = listener
            .local_addr()
            .expect("a bound listener has an address");
        let client = std::net::TcpStream::connect(address).expect("the listener refused a connect");
        // Held for the length of the case: a peer that has gone leaves the read
        // below answering end-of-stream instead of waiting for its deadline.
        let peer = listener.accept().expect("the connect was never accepted");
        let mut socket = nvs_host::net::NvsTcp::from_std(client)
            .expect("the platform refused a non-blocking socket");
        let expiring = std::time::Instant::now() + std::time::Duration::from_millis(20);
        nvs_host::net::Deadline::set_deadline(&mut socket, Some(expiring));
        assert_eq!(
            nvs_host::net::Deadline::deadline(&socket),
            Some(expiring),
            "the deadline did not land on the stream that waits"
        );

        // 3. A read past it gives up, and this module's own mapping turns that
        //    into an `IOError` — the connection was abandoned part way
        //    through a message and is spent, which is what that class says.
        // The read is judged against the deadline itself, not against a clock
        // started after it was set: time spent between the two on a loaded
        // runner is already behind the deadline.
        let mut buffer = [0_u8; 8];
        let expired = std::io::Read::read(&mut socket, &mut buffer)
            .expect_err("a read behind a deadline, from a peer that says nothing, answered");
        assert_eq!(expired.kind(), std::io::ErrorKind::TimedOut);
        assert!(
            std::time::Instant::now() >= expiring,
            "the read gave up before the deadline it was given"
        );
        let thrown = statement_failure(QUERY, &Value::null(), Some("select 1"), false, &expired);
        assert!(
            matches!(thrown, Fault::Thrown(ThrownClass::Io, _)),
            "a statement that ran out of time did not throw an `IOError`"
        );
        drop(peer);
    }

    /// A PostgreSQL peer on loopback that completes the startup in the clear
    /// and then reads every statement without answering one, until the client
    /// closes the connection.
    fn silent_postgres(listener: std::net::TcpListener) {
        use std::io::Read as _;

        let mut stream = crate::tests::postgres::started(&listener);
        let mut sink = [0_u8; 512];
        while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
    }

    /// `rule:errors/on-limit` on a statement: a reply wait that reaches the
    /// request's `[limits] wall_time` ends the request with the wall-time
    /// `FATAL`, which no `catch` sees, and never with a catchable `DbError` or
    /// `IOError`. The statement names no `timeout`, so only the scheduler's
    /// park funnel can end its wait.
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_statement_wait_that_ends_at_the_wall_deadline_is_the_wall_time_fatal() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let address = listener
            .local_addr()
            .expect("a bound listener has an address");
        let peer = std::thread::spawn(move || silent_postgres(listener));

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let ended = std::rc::Rc::new(std::cell::RefCell::new(None));
        let seen = std::rc::Rc::clone(&ended);
        sched.spawn(
            nvs_runtime::Ctx::buffered(),
            nvs_runtime::TaskRoot::Request,
            move |ctx| {
                // 1. The handshake completes while the request has no wall time.
                let block = nvs_config::tree::Database {
                    driver: Some(String::from("postgres")),
                    host: Some(String::from("127.0.0.1")),
                    user: Some(String::from("app")),
                    database: Some(String::from("shop")),
                    password: Some(String::from("secret")),
                    ..nvs_config::tree::Database::default()
                };
                let target =
                    nvs_db::PgTarget::resolve(&block).expect("a `postgres` block resolves");
                let opened = nvs_db::PgConn::connect(address, &target, None)
                    .expect("the peer completes the startup");
                let key = ctx.hold_open_connection(
                    None,
                    None,
                    Box::new(nvs_db::Connection::Postgres(opened)),
                );

                // 2. The request's `wall_time` moves to one nanosecond, so its
                //    deadline has passed before the statement goes out.
                let table: toml::Table = "[limits]\nwall_time = \"1ns\"\n"
                    .parse()
                    .expect("the case writes valid TOML");
                ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
                    config: table
                        .clone()
                        .try_into()
                        .expect("the case writes a block this tree has"),
                    table,
                    ..nvs_config::Snapshot::default()
                }));
                let at = ctx
                    .safepoint_view()
                    .wall_deadline()
                    .expect("a request with a `wall_time` has a deadline");
                while std::time::Instant::now() < at {
                    std::hint::spin_loop();
                }

                // 3. The statement goes out through the member, and the peer
                //    never answers it.
                let receiver =
                    crate::instance::build(&CONNECTION, [Value::uint(key), Value::text("main")]);
                let sql = Value::text("select 1");
                let params = Value::array(NvsArray::new());
                let status = nvs_runtime::call(
                    nvs_core_db_connection_query::HELPER,
                    ctx,
                    &[receiver, sql, params, Value::null(), Value::int(0)],
                )
                .err();
                let message = ctx.pending().map(|text| text.into_owned());
                released(receiver);
                released(sql);
                released(params);
                *seen.borrow_mut() = Some((status, message));
            },
        );

        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (status, message) = ended
            .borrow_mut()
            .take()
            .expect("the request's task never ran to its end");
        assert_eq!(
            status,
            Some(nvs_runtime::FATAL),
            "a statement wait past the wall deadline ended in something a `catch` sees: {message:?}"
        );
        let message = message.expect("a FATAL carries a message");
        assert!(
            message.starts_with(nvs_runtime::Ctx::WALL_TIME_EXCEEDED),
            "{message}"
        );
        drop(sched);
        peer.join().expect("the peer thread panicked");
    }

    /// `rule:core-classes/db-statement-members`'s buffered read, which is the
    /// whole difference between `query` and `queryEach`: every row is in memory
    /// before the call returns, and the connection is free from that moment.
    ///
    /// **Asserted on a real engine**, because a claim about buffering that
    /// never stepped a statement would be a claim about this crate's guess at
    /// one. [`sqlite_rows`] is the arm [`queried_rows`] takes for this driver,
    /// and what it answers is exactly the two arrays a `Core\Db\Rows` is built
    /// from — so the member's own shape is what is read here, one layer under
    /// the receiver this crate cannot build (the playbook's bullet owns why).
    ///
    /// Three claims, because the first two alone look right: the result holds
    /// every row before anything walks it, the descriptions belong to the
    /// statement rather than to a row, and the connection runs the next
    /// statement with the first result still in hand. A member that streamed
    /// would pass the first two and fail the third.
    ///
    /// The `.nvst` half runs the same read through a program, where `count`
    /// and the walk are reached the way a caller reaches them.
    // covers: Core\Db\Connection::query
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_read_holds_every_row_before_it_returns_and_frees_the_connection() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query(
            "create table notes (id integer primary key, text text not null)",
            Vec::new(),
        )
        .expect("the schema is applied");
        conn.query(
            "insert into notes (text) values ('buy milk'), ('call Ana'), ('book train')",
            Vec::new(),
        )
        .expect("the rows are written");

        // The statement a bound `query` reaches this arm with: the placeholder
        // rewrite (`rule:core-classes/db-parameters`) has
        // already run, so the text is in the driver's own placeholder spelling
        // and the binds are in the *statement's* order.
        let ctx = nvs_runtime::Ctx::buffered();
        let statement = crate::db::bind::Statement {
            key: 0,
            block: Value::null(),
            sql: String::from("select id, text from notes where id >= ? order by id"),
            binds: crate::db::bind::Binds::sqlite(vec![nvs_db::SqliteValue::Int(2)]),
            plain_binds: false,
        };
        let (answered, _) = sqlite_rows(
            &mut conn,
            &statement,
            None,
            crate::db::span::QueryWatch::named(&ctx, None),
            "query",
        )
        .expect("a `select` over an open connection answers its rows");

        // 1. Every row is already in the array. Nothing has walked the result,
        //    and the count is the server's rather than a guess at it.
        assert_eq!(
            answered.rows.count(),
            2,
            "a buffered read answered a result that does not hold every row"
        );

        // 2. One description per column the *statement* named, and not per cell
        //    of a row — `id` and `text`, whatever the rows under them hold.
        assert_eq!(
            answered.columns.count(),
            2,
            "the descriptions do not describe the statement's own columns"
        );

        // 3. And the connection is free with the result still in hand, which is
        //    what `queryEach` cannot say: its walk holds the connection until the
        //    rows are gone.
        conn.query("insert into notes (text) values ('pay rent')", Vec::new())
            .expect("the connection is free the moment the read returns");
        assert_eq!(
            answered.rows.count(),
            2,
            "the result changed under a statement that ran after it"
        );
    }

    /// **Every row of one result uses the same key strings.** The keys are
    /// made once, before the first row, so each column's key string has one
    /// reference per row and no row allocates a key of its own.
    // covers: Core\Db\Connection::query
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_results_rows_share_one_set_of_keys() {
        const ROWS: usize = 50;
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        conn.query(
            "create table notes (id integer primary key, text text not null)",
            Vec::new(),
        )
        .expect("the schema is applied");
        for n in 0..ROWS {
            conn.query(
                "insert into notes (text) values (?)",
                vec![nvs_db::SqliteValue::Text(format!("note {n}"))],
            )
            .expect("a row is written");
        }

        let ctx = nvs_runtime::Ctx::buffered();
        let statement = crate::db::bind::Statement {
            key: 0,
            block: Value::null(),
            sql: String::from("select id, text from notes order by id"),
            binds: crate::db::bind::Binds::sqlite(Vec::new()),
            plain_binds: false,
        };
        let (answered, _) = sqlite_rows(
            &mut conn,
            &statement,
            None,
            crate::db::span::QueryWatch::named(&ctx, None),
            "query",
        )
        .expect("a `select` over an open connection answers its rows");
        assert_eq!(answered.rows.count(), ROWS, "the result lost rows");

        // 1. The first row's two keys, read back with one reference each of
        //    the test's own.
        let first = answered
            .rows
            .get_index(0)
            .and_then(|row| row.as_array().map(|row| (row.key_at(0), row.key_at(1))))
            .expect("the first row is an array");
        let (Some(id), Some(text)) = first else {
            panic!("the first row has no two keys");
        };

        // 2. Each key string is the one every row uses, so its count grows
        //    with the rows. A hashed row keeps its key in its entry and in its
        //    index, so a row that made its own key would leave this count at
        //    3, whatever the number of rows.
        assert!(
            id.refcount() > ROWS,
            "the rows do not share the `id` key: {} references",
            id.refcount()
        );
        assert!(
            text.refcount() > ROWS,
            "the rows do not share the `text` key: {} references",
            text.refcount()
        );
    }

    /// **A buffered read stops at the memory ceiling while its rows arrive.**
    /// The result here is about twenty megabytes and the request may hold two.
    /// SQLite steps the statement on a pool thread with no ceiling of its own,
    /// so the job is handed the request's headroom and stops at it. The request
    /// then ends with the limit's `FATAL`, and its own peak stays near the
    /// ceiling because the rows never crossed back.
    // covers: Core\Db\Connection::query
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_buffered_read_stops_at_the_memory_ceiling_before_its_last_row() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");

        let limit = 2 << 20;
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_memory_limit(limit);
        let statement = crate::db::bind::Statement {
            key: 0,
            block: Value::null(),
            sql: String::from(
                "with recursive many(n) as (select 1 union all select n + 1 from many \
                 where n < 1000) select n, hex(zeroblob(10000)) as filler from many",
            ),
            binds: crate::db::bind::Binds::sqlite(Vec::new()),
            plain_binds: false,
        };
        let read = sqlite_rows(
            &mut conn,
            &statement,
            None,
            crate::db::span::QueryWatch::named(&ctx, None),
            "query",
        );

        // 1. The read stops, and the request reports the limit's breach.
        assert!(
            read.is_err(),
            "a result ten times the ceiling was read whole"
        );
        drop(read);
        let breach = ctx
            .memory_breach()
            .expect("a read stopped at the ceiling leaves the request over its limit");
        assert!(
            format!("{breach:?}").contains("memory limit"),
            "the breach does not name the limit: {breach:?}"
        );

        // 2. The request never held the result: its peak stays near the ceiling.
        assert!(
            ctx.memory_peak() < 2 * limit,
            "the request held {} bytes under a ceiling of {limit}",
            ctx.memory_peak()
        );

        // 3. The connection runs the next statement.
        conn.query("select 1", Vec::new())
            .expect("the connection is free after a read stopped at the ceiling");
    }

    /// A short statement may name a column with a long name many times, and the result describes
    /// each one.
    // covers: Core\Db\Connection::query
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_result_with_many_long_column_names_stops_at_the_memory_limit() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        let name = "c".repeat(64 << 10);
        conn.query(&format!("create table t (\"{name}\" int)"), Vec::new())
            .expect("the table is made");
        let conn = std::cell::RefCell::new(conn);

        // 1. The names of the 50 columns are 3 MiB for each copy of them.
        let statement = crate::db::bind::Statement {
            key: 0,
            block: Value::null(),
            sql: format!("select {} from t", ["t.*"; 50].join(", ")),
            binds: crate::db::bind::Binds::sqlite(Vec::new()),
            plain_binds: false,
        };
        let whole = std::cell::Cell::new(0);
        let most = crate::tests::limit::most_past_the_limit_in(|ctx| {
            let read = sqlite_rows(
                &mut conn.borrow_mut(),
                &statement,
                None,
                crate::db::span::QueryWatch::named(ctx, None),
                "query",
            );
            if read.is_ok() && ctx.memory_breach().is_none() {
                whole.set(whole.get() + 1);
            }
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");

        // 2. The larger limits let the result through.
        assert!(whole.get() > 0, "no limit let the result through");

        // 3. The text of a statement is copied for the thread that runs it.
        let long = format!("select 1 /* {} */", "x".repeat(3 << 19));
        for batch in [false, true] {
            let most = crate::tests::limit::most_past_the_limit_in(|_| {
                let conn = conn.borrow();
                if batch {
                    drop(conn.execute_many(&long, Vec::new()));
                } else {
                    drop(conn.query(&long, Vec::new()));
                }
            });
            assert!(
                most < 256 << 10,
                "{most} bytes past the limit, batch: {batch}"
            );
        }
    }

    /// A walk describes its columns before its first row, and the limit counts them.
    // covers: Core\Db\Connection::queryEach
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_walk_with_many_long_column_names_stops_at_the_memory_limit() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let table = format!("create table t (\"{}\" int)", "c".repeat(64 << 10));
        let sql = format!("select {} from t", ["t.*"; 50].join(", "));
        let opened = std::cell::Cell::new(0);
        let most = crate::tests::limit::most_past_the_limit_in(|_| {
            let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
            conn.query(&table, Vec::new()).expect("the table is made");
            if conn.stream(&sql, Vec::new()).is_ok() {
                opened.set(opened.get() + 1);
            }
        });
        assert!(most < 256 << 10, "{most} bytes past the limit");
        assert!(opened.get() > 0, "no limit let the walk open");
    }

    /// **`Core\Db\Write::changed` is the count the server itself reported, and
    /// on SQLite every statement reports one.** Its absent case is a command
    /// tag that carries no count, and this driver sends no tag at all: what
    /// [`sqlite_write`] can read is a number for every statement kind, so the
    /// `?uint` is present throughout and holds whatever `affected` folds.
    ///
    /// **Asserted after a statement that really changed rows**, which is
    /// `nvs_db::sqlite`'s own reason: `sqlite3_changes` describes the last
    /// data-changing statement on the connection, so a count read on a quiet
    /// connection passes whether this statement's own count is reported or an
    /// earlier statement's is.
    ///
    /// The `.nvst` half runs the same statements through a program, where the
    /// `?uint` is unwrapped the way a caller unwraps it.
    // covers: Core\Db\Write::changed
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_sqlite_write_reports_a_count_for_every_statement_kind() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        let ctx = nvs_runtime::Ctx::buffered();

        // The statement a bound `execute` reaches this arm with, for the binds
        // the sibling case above gives: nothing below binds a value, so every
        // count is the statement's own rather than an argument's.
        let mut changed = |sql: &str| -> Option<u64> {
            let statement = crate::db::bind::Statement {
                key: 0,
                block: Value::null(),
                sql: String::from(sql),
                binds: crate::db::bind::Binds::sqlite(Vec::new()),
                plain_binds: false,
            };
            let (written, _) = sqlite_write(
                &mut conn,
                &statement,
                None,
                crate::db::span::QueryWatch::named(&ctx, None),
                EXECUTE,
            )
            .expect("a statement over an open connection answers its counts");
            written.changed
        };

        // 1. A schema and three rows: the write's count is the rows it changed.
        assert_eq!(
            changed("create table t (id integer primary key, name text not null)"),
            Some(0)
        );
        assert_eq!(
            changed("insert into t (name) values ('ada'), ('grace'), ('alan')"),
            Some(3)
        );

        // 2. Three rows are now behind every statement below, so a count that
        //    is not the statement's own has something to report as this one's.
        for quiet in [
            "create table u (id integer primary key)",
            "drop table u",
            "update t set name = 'nobody' where id = 99",
        ] {
            assert_eq!(
                changed(quiet),
                Some(0),
                "`{quiet}` reported no count, or reported the insert's rows"
            );
        }

        // 3. And the driver goes on counting after them.
        assert_eq!(changed("delete from t"), Some(3));
    }

    /// **`Core\Db\Write::lastId` is the key of the row this statement inserted,
    /// and `null` where there is no key a `uint` holds.** One statement writing
    /// several rows answers the last row's key, which is all SQLite reports and
    /// all `Db\Write` promises; a row written with a negative key has none to
    /// report, since [`sqlite_write`]'s `u64::try_from` is where a `?uint`
    /// stops.
    ///
    /// **A statement that inserted nothing answers `null`**, which is the half
    /// `sqlite3_last_insert_rowid` cannot give on its own: that value belongs
    /// to the connection, so an `update` after an insert reports the insert's
    /// key. `nvs_db::sqlite`'s doc § *Which statement inserted a row* owns what
    /// this driver reads instead and what it costs per row.
    ///
    /// The `.nvst` half runs the same statements through a program, where the
    /// `?uint` is unwrapped the way a caller unwraps it.
    // covers: Core\Db\Write::lastId
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_sqlite_write_carries_the_key_of_the_row_it_inserted() {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(":memory:")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("a `sqlite` block resolves");
        let mut conn = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        let ctx = nvs_runtime::Ctx::buffered();

        let mut last_id = |sql: &str| -> Option<u64> {
            let statement = crate::db::bind::Statement {
                key: 0,
                block: Value::null(),
                sql: String::from(sql),
                binds: crate::db::bind::Binds::sqlite(Vec::new()),
                plain_binds: false,
            };
            let (written, _) = sqlite_write(
                &mut conn,
                &statement,
                None,
                crate::db::span::QueryWatch::named(&ctx, None),
                EXECUTE,
            )
            .expect("a statement over an open connection answers its key");
            written.last_id
        };

        // 1. A schema hands back no key, and the first row written is row 1.
        assert_eq!(
            last_id("create table t (id integer primary key, name text not null)"),
            None
        );
        assert_eq!(last_id("insert into t (name) values ('ada')"), Some(1));

        // 2. Three rows in one statement, and the key is the last row's.
        assert_eq!(
            last_id("insert into t (name) values ('grace'), ('alan'), ('kay')"),
            Some(4)
        );

        // 3. A key below zero is no `uint`, so the write carries no key at all
        //    rather than a number that wrapped around.
        assert_eq!(
            last_id("insert into t (id, name) values (-5, 'below zero')"),
            None
        );

        // 4. And the three kinds that insert nothing each answer nothing, where
        //    the connection's own last-insert-rowid would answer row 4's key.
        assert_eq!(last_id("insert into t (name) values ('lynn')"), Some(5));
        for quiet in [
            "update t set name = 'nobody' where id = 1",
            "delete from t where id = -5",
            "create table u (id integer primary key)",
            "select name from t",
        ] {
            assert_eq!(
                last_id(quiet),
                None,
                "`{quiet}` inserted no row and reported a key anyway"
            );
        }

        // 5. A statement that inserts again is unaffected by them.
        assert_eq!(last_id("insert into t (name) values ('mary')"), Some(6));
    }

    /// One of a [`WRITE`]'s three counts, read the way `Core\Db\Write`'s own
    /// reader reads it — [`write_count`] is the body all three members share.
    fn read(write: Value, member: &str, at: usize) -> Value {
        write_count(&[write], member, at)
            .expect("a `Core\\Db\\Write` slot holds a `uint` or a `null`")
    }

    /// **`Core\Db\Write::lastId` is `null` on SQL Server, and that is an answer
    /// rather than a gap.** The token stream carries no generated key at all,
    /// which [`tds_write`] argues in full, so that arm reports
    /// [`Written::keyless`] and this is what a caller reads off the instance it
    /// is handed.
    ///
    /// The affected count is asserted beside it because the two travel
    /// together: an arm that dropped the count while dropping the key would
    /// look exactly like this one from the `lastId` side alone. `affected`
    /// folds an absent count to `0` and `changed` keeps it, so a command that
    /// carries no count at all is one of the three cases here.
    ///
    /// This crate can build no `nvs_db::Connection`, which the playbook's own
    /// bullet owns, so what runs a statement against a real SQL Server is
    /// `bun nv db-matrix`.
    // covers: Core\Db\Write::lastId
    #[test]
    fn a_sql_server_write_answers_no_key_and_keeps_the_count_it_was_given() {
        for changed in [Some(3), Some(0), None] {
            let write = write_object(&Written::keyless(changed));

            assert_eq!(
                read(write, "lastId", LAST_ID_AT).tag(),
                Some(Tag::Null),
                "a key was reported for a driver that carries none"
            );
            assert_eq!(read(write, "changed", CHANGED_AT).as_uint(), changed);
            assert_eq!(
                read(write, "affected", AFFECTED_AT).as_uint(),
                Some(changed.unwrap_or(0))
            );

            released(write);
        }
    }

    /// **A key the driver reported is the key the caller reads**, and an absent
    /// one reads `null`: the half of `lastId` that happens after a driver
    /// has answered, on the four backends that carry a key.
    ///
    /// `8` is PostgreSQL's own id from `nvs_db::pg`'s
    /// `the_last_id_is_the_returning_rows_and_never_the_insert_tag`, where that
    /// driver reads the last `RETURNING` row *after* the stream is drained —
    /// which is why [`postgres_write`] drains before it reads. What this
    /// asserts is the step after: the number the arm was given is the number
    /// the member answers.
    ///
    /// `0` is the case that separates the two absences. A row can be written
    /// with key `0` on SQLite, and a statement that generated no key reports an
    /// absence rather than a zero on every driver, so an arm folding either one
    /// into the other fails here while still looking right on a plain insert.
    // covers: Core\Db\Write::lastId
    #[test]
    fn a_key_the_driver_reported_is_the_key_the_caller_reads() {
        for last_id in [Some(8), Some(0), None] {
            let write = write_object(&Written {
                changed: Some(1),
                last_id,
            });

            let read_back = read(write, "lastId", LAST_ID_AT);
            assert_eq!(read_back.as_uint(), last_id);
            assert_eq!(read_back.tag() == Some(Tag::Null), last_id.is_none());
            assert_eq!(read(write, "affected", AFFECTED_AT).as_uint(), Some(1));

            released(write);
        }
    }

    /// The rewritten text of one set, as [`batch_of`] reads it before comparing
    /// it with the first set's — a statement binding one `inList` of `ids`.
    ///
    /// The set is released here, so the caller owes nothing: what it is handed
    /// back is the text alone, which is the whole of what the agreement is
    /// decided on.
    fn batched_sql(dialect: nvs_db::Dialect, encode: Encoder, ids: &[i64]) -> String {
        let mut list = NvsArray::new();
        for id in ids {
            list.append(Value::int(*id));
        }
        let mut set = NvsArray::new();
        set.append(crate::instance::build(&IN_LIST, [Value::array(list)]));
        let set = Value::array(set);
        let sql = Value::text("select id from notes where id in (?)");
        let statement = statement_in(
            dialect,
            encode,
            0,
            0,
            Value::null(),
            &[Value::null(), sql, set],
            "executeMany",
        )
        .expect("a set binding one `inList` rewrites");
        released(set);
        released(sql);
        statement.sql
    }

    /// `rule:core-classes/db-statement-members`'s batch agreement, asserted at
    /// the seam [`batch_of`] decides it on: every set of one `executeMany`
    /// rewrites to the same statement text, or the sets are two statements and
    /// the batch is refused.
    ///
    /// **The comparison is on the rewritten text and not on a count of
    /// `$params`**, which is the whole of the rule. `rule:core-classes/db-parameters`'s `inList`
    /// expands to one marker per element, so the two sets below each hold one
    /// argument and bind a different number of values — a batch comparing
    /// lengths would accept the pair and send the second set against the first
    /// set's statement.
    ///
    /// [`batch_of`] itself is one layer above what this crate can reach: it
    /// reads the driver off a filed connection, and no `nvs_db::Connection` can
    /// be built in a `-p nvs-stdlib` test at all, which the playbook's own
    /// bullet owns. [`rendering_for`] is that read's pure half, so what runs
    /// below is the rewrite the member performs, set by set.
    // covers: Core\Db\Connection::executeMany
    #[test]
    fn a_batch_is_one_statement_only_where_every_set_rewrites_the_same_way() {
        let (dialect, encode) = rendering_for(nvs_db::Driver::Sqlite);

        let two = batched_sql(dialect, encode, &[1, 2]);
        let other_two = batched_sql(dialect, encode, &[7, 8]);
        let three = batched_sql(dialect, encode, &[1, 2, 3]);

        // 1. Two sets of the same width are one statement, whatever they bind:
        //    the values differ and the text the batch agreed on does not.
        assert_eq!(
            two, other_two,
            "two sets of the same width rewrote to different statements, so a batch of them \
             would be refused for binding the values it was given"
        );

        // 2. And one element wider is a different statement, which is what the
        //    member throws a `LogicError` for rather than sending.
        assert_ne!(
            two, three,
            "a wider `inList` rewrote to the same statement, so a batch would send a set \
             against a text with a marker too few"
        );
    }

    /// One row of [`one_sqlite_cell_reads_as_five_things_under_five_declarations`]'s
    /// sweep: a declared type, a cell every row of the sweep shares the storage
    /// class of, and the question the answer has to say yes to.
    type Declared = (&'static str, &'static str, fn(Value) -> bool);

    /// One SQLite result column, declared as `declared` — the half of
    /// [`nvs_db::SqliteColumn`] every case below varies.
    fn sqlite_column(declared: &str) -> nvs_db::SqliteColumn {
        nvs_db::SqliteColumn {
            name: "c".to_owned(),
            declared: Some(declared.to_owned()),
        }
    }

    /// `rule:core-classes/db-column-types`'s SQLite rule, asserted
    /// as the **agreement** it is: one cell, five declarations, five different
    /// answers.
    ///
    /// The point is that the storage class is constant across the sweep and the
    /// answer is not, which is the whole of "mapping keys off the *declared*
    /// column type" — a decoder that read the cell instead would answer `TEXT`
    /// five times and still look right on any one line of it.
    #[test]
    fn one_sqlite_cell_reads_as_five_things_under_five_declarations() {
        let text = |held: &str| nvs_db::SqliteValue::Text(held.to_owned());
        let cases: [Declared; 5] = [
            ("date", "2026-09-03", |value| {
                crate::instance::is_instance(value, &crate::time::DATE)
            }),
            ("datetime", "2026-09-03 10:11:12", |value| {
                crate::instance::is_instance(value, &crate::time::DATETIME)
            }),
            ("time", "10:11:12", |value| {
                crate::instance::is_instance(value, &crate::time::TIME_OF_DAY)
            }),
            ("uuid", "3f2504e0-4f89-41d3-9a0c-0305e82c3301", |value| {
                crate::instance::is_instance(value, &crate::uuid::CLASS)
            }),
            ("text", "2026-09-03", |value| value.tag() == Some(Tag::Str)),
        ];
        for (declared, held, is_wanted) in cases {
            let read = sqlite_column_value(&sqlite_column(declared), text(held), 0, "query")
                .unwrap_or_else(|_| panic!("`{held}` is what a `{declared}` column holds"));
            assert!(
                is_wanted(read),
                "a `{declared}` column holding \"{held}\" read back as the wrong type"
            );
            released(read);
        }
    }

    /// The other half of `rule:core-classes/db-column-types`' SQLite sentence —
    /// "throws on a value that does not parse" — asserted on
    /// **both sides of the bound**: the same declaration, one cell it describes
    /// and one it does not.
    ///
    /// `20260903` is the case the decoder is written around: it is a perfectly
    /// good `INTEGER` and a plausible spelling of the date beside it, and the
    /// column's own word is the only thing that says it is not one. A decoder
    /// that guessed would answer a date for both lines.
    #[test]
    fn a_sqlite_cell_the_declaration_does_not_describe_throws() {
        let column = sqlite_column("date");
        let accepted = sqlite_column_value(
            &column,
            nvs_db::SqliteValue::Text("2026-09-03".to_owned()),
            0,
            "query",
        )
        .expect("a rendered date is what a `date` column holds");
        assert!(crate::instance::is_instance(accepted, &crate::time::DATE));
        released(accepted);

        for cell in [
            nvs_db::SqliteValue::Int(20_260_903),
            nvs_db::SqliteValue::Text("the third".to_owned()),
        ] {
            let refused = sqlite_column_value(&column, cell, 0, "query")
                .expect_err("neither is a date, whatever it would be in another column");
            let Fault::Thrown(_, why) = refused else {
                panic!("an unparsable SQLite value is a throw a program can catch");
            };
            assert!(
                why.contains("is declared `date`"),
                "the refusal names the declaration and not the cell: {why}"
            );
        }
    }

    /// A `DECIMAL` column reads back through every storage class SQLite's
    /// NUMERIC affinity can leave in one, which is what makes the column usable
    /// at all — [`sqlite_column_value`]'s own doc argues the `REAL` arm.
    ///
    /// A `BOOLEAN` is the same shape with the `bool` conversion's bound on it
    /// (`rule:core-classes/db-column-types`): `0` and `1` cross
    /// and a stored `7` does not, which is [`requested_bool`]'s rule reached
    /// from the map rather than from a request.
    #[test]
    fn a_sqlite_decimal_crosses_from_three_classes_and_a_bool_from_two() {
        let exact = |value: Value| {
            value
                .as_decimal()
                .map(|held| held.to_string())
                .expect("the column is declared `decimal`")
        };
        let column = sqlite_column("decimal(10,2)");
        for (cell, rendered) in [
            (nvs_db::SqliteValue::Text("1.25".to_owned()), "1.25"),
            (nvs_db::SqliteValue::Int(3), "3"),
            (nvs_db::SqliteValue::Real(1.25), "1.25"),
        ] {
            let read = sqlite_column_value(&column, cell, 0, "query").expect("a number crosses");
            assert_eq!(exact(read), rendered);
        }
        assert!(
            sqlite_column_value(
                &column,
                nvs_db::SqliteValue::Text("not a number".to_owned()),
                0,
                "query"
            )
            .is_err()
        );

        let flag = sqlite_column("boolean");
        for (held, want) in [(0, false), (1, true)] {
            let read = sqlite_column_value(&flag, nvs_db::SqliteValue::Int(held), 0, "query")
                .expect("`0` and `1` are the whole of what a flag column holds");
            assert_eq!(read.as_bool(), Some(want));
        }
        assert!(
            sqlite_column_value(&flag, nvs_db::SqliteValue::Int(7), 0, "query").is_err(),
            "a stored `7` throws rather than reading as PHP's `true`"
        );
    }
}
