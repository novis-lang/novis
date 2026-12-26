//! What only a real server proves about a connection, run rather than read:
//! `rule:core-classes/db-streaming`'s promises — a walk that answers on the
//! driver the harness named, constant memory over a result set whose size the
//! answer must not depend on, and the second statement refused — and the
//! version the handshake delivered, which `Core\Db\Connection::serverVersion`
//! answers out of the connection with no statement of its own.
//!
//! One case here needs no server and says so in its own doc:
//! `streamAs<T>`'s answer is decided while compiling, so a leg has nothing to
//! add to it, and it sits beside the walk it is that walk at a written type.
//!
//! **These cases live in this crate because the promise is the member's, not a
//! driver's.** `crates/nvs-stdlib/src/db/stream.rs` is where
//! `Core\Db\Connection::queryEach` lives, and its in-crate
//! `stream_answers_rows_without_holding_the_result_set` counts the one parked
//! `Db\Row` over a thousand rows with no wire underneath it at all. What that
//! test cannot reach is the other half of the same sentence — the read state a
//! driver leaves between two steps, `rule:core-classes/a-stream-parks-its-read-on-the-connection` — because a
//! socket is what no `-p nvs-stdlib` unit test has. These cases are that half,
//! and they assert it through `nvs_db`'s own connections: the walk is asked for
//! one row at a time and the connection is watched between the steps.
//!
//! The skip rule is `nvs-db`'s, because it is the same harness: a process that
//! finds `NVS_DB_MATRIX_DRIVER` unset asserts nothing at all, so `bun
//! nv verify` is green on a machine with no containers and
//! `bun nv db-matrix` is what makes these assertions happen.
//! [`nvs_db::matrix`]'s module doc owns that rule and why a field that is *set
//! but unusable* panics instead.
//!
//! **Every case runs on whichever driver this process was pointed at, and one
//! case is written rather than five.** The statement a walk is opened over is
//! [`counting`] — the same series of whole numbers in each backend's own
//! spelling — so what changes between the legs is the dialect and never the
//! assertion, which is exactly what `rule:core-classes/db-streaming`'s *both members answer
//! on all five drivers* claims. Nothing here creates a table: a generated
//! series needs no schema, no cleanup and no isolation from the case running
//! beside it.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use nvs_config::db::PoolBounds;
use nvs_config::tree::Database;
use nvs_db::matrix::{self, Location, Server};
use nvs_db::{
    Connection, Driver, MariaConn, MariaTarget, MySqlConn, MySqlTarget, PgConn, PgTarget,
    SqliteTarget, SqliteValue, State, TdsConn, TdsTarget,
};
use nvs_runtime::OwnedValue;
use nvs_runtime::pool::{self, Ticket};

/// How long the whole of one handshake here may take.
///
/// The bound `crates/nvs-db/tests/handshake.rs` uses, for its reason: the
/// server is a container the harness may have started moments ago, and a matrix
/// leg that hangs reports nothing at all. The walk itself files no deadline —
/// what a bound would cover is the whole series rather than one step, so a slow
/// container would report as a broken promise.
const DEADLINE: Duration = Duration::from_secs(10);

/// How many rows the constant-memory case walks.
///
/// The thousand `stream_answers_rows_without_holding_the_result_set` sweeps for
/// the same reason it does: the number the answer must not depend on is the
/// result set's size, and three rows is a size every buffering implementation
/// also survives.
const ROWS: i64 = 1_000;

/// The statement a second one is attempted with, and the one that proves an
/// ended walk left the connection usable.
///
/// Every backend answers it and none needs a table for it.
const PROBE: &str = "select 1";

/// This process's connection, opened to whatever the harness published, or
/// `None` because no harness pointed it anywhere.
///
/// Two shapes of `None` and neither is a failure: no harness at all, and a leg
/// published on a Unix-domain socket. This file opens no connection over a
/// socket, so a socket leg runs none of its cases.
fn leg() -> Option<Connection> {
    let endpoint = matrix::endpoint()?;
    match endpoint.location {
        Location::Server(server) => Some(over_wire(endpoint.driver, &server)),
        Location::File(path) => {
            let block = Database {
                driver: Some(String::from("sqlite")),
                path: Some(path.display().to_string()),
                ..Database::default()
            };
            let target = SqliteTarget::resolve(&block).expect("the block resolves to a path");
            Some(Connection::Sqlite(
                nvs_db::sqlite::open(&target).expect("the harness's scratch database opens"),
            ))
        }
        Location::Socket(_) => None,
    }
}

/// A connection to `server`, as a request that found the pool empty opens one.
///
/// **The four targets differ in their type and in nothing else**, so the arms
/// are a macro rather than four copies of one field list — `queue.rs`'s own
/// opener beside this file makes the same trade for the three it reaches:
/// `rule:core-classes/db-connection-is-named`'s settings are the same seven for every driver that has a
/// wire, and what changes between them is which `connect` reads them.
fn over_wire(driver: Driver, server: &Server) -> Connection {
    let addr: SocketAddr = (server.host.as_str(), server.port)
        .to_socket_addrs()
        .expect("the matrix host is an address")
        .next()
        .expect("the matrix host resolves to somewhere");
    let deadline = Some(Instant::now() + DEADLINE);

    macro_rules! connect_as {
        ($target:ident, $conn:ident, $arm:path) => {
            $arm(
                $conn::connect(
                    addr,
                    &$target {
                        host: &server.host,
                        user: &server.user,
                        password: &server.password,
                        database: &server.database,
                        tls: nvs_host::tls::CallPolicy::bundled(Some(server.ca.as_path())),
                        time_zone: 0,
                        statement_cache: 8,
                    },
                    deadline,
                )
                .expect("the matrix server accepts a handshake verified against its own anchor"),
            )
        };
    }

    match driver {
        Driver::Postgres => connect_as!(PgTarget, PgConn, Connection::Postgres),
        Driver::MySql => connect_as!(MySqlTarget, MySqlConn, Connection::MySql),
        Driver::MariaDb => connect_as!(MariaTarget, MariaConn, Connection::MariaDb),
        Driver::SqlServer => connect_as!(TdsTarget, TdsConn, Connection::SqlServer),
        // Spelled rather than left to a `_`, exactly as `queue.rs`'s opener
        // spells the drivers it skips: SQLite is reached by path and [`leg`]
        // has already opened it, so a location arriving here is a harness
        // publishing a SQLite server rather than a case to skip.
        Driver::Sqlite => unreachable!("SQLite is a file, and `leg` opens it from its path"),
    }
}

/// `rows` whole numbers counting up from one, in `driver`'s own spelling.
///
/// A generated series rather than a table, because a walk is the only thing
/// under test: a `create table` would put a schema, a cleanup and an isolation
/// question between the case and the promise it is asserting. The spellings are
/// each backend's own for the reason `queue.rs`'s ad-hoc statements are —
/// `rule:core-classes/db-parameters`'s rewriter is what a *program*'s statement goes through, and
/// reaching for it here would put a second translator between a case and the
/// server it is asserting about.
///
/// The cast is what makes one assertion answer for five backends:
/// `rule:core-classes/db-column-types`'s `int` is what every one of these
/// columns then describes as, so [`whole`] reads the same row of the type map
/// whichever leg this is. SQL Server needs its
/// recursion bound lifted by hand — the default stops a recursive common table
/// expression at a hundred rows, and that is a server setting rather than
/// anything this walk could ask for.
fn counting(driver: Driver, rows: i64) -> String {
    match driver {
        Driver::Postgres => {
            format!("select n::bigint as n from generate_series(1, {rows}) as g(n)")
        }
        Driver::MySql | Driver::MariaDb => format!(
            "with recursive counted (n) as (select 1 union all select n + 1 from counted where n \
             < {rows}) select cast(n as signed) as n from counted"
        ),
        Driver::SqlServer => format!(
            "with counted (n) as (select 1 union all select n + 1 from counted where n < {rows}) \
             select cast(n as bigint) as n from counted option (maxrecursion 0)"
        ),
        Driver::Sqlite => format!(
            "with recursive counted (n) as (select 1 union all select n + 1 from counted where n \
             < {rows}) select cast(n as integer) as n from counted"
        ),
    }
}

/// Opens a walk over `sql`, answering how many columns the server described.
///
/// The description is counted rather than returned because it borrows the
/// connection, and every step below needs the connection back.
///
/// # Errors
///
/// Whatever the driver's own `stream` answered — a refusal [`recorded_refusal`]
/// is what reads.
fn stream(conn: &mut Connection, sql: &str) -> io::Result<usize> {
    match conn {
        Connection::Postgres(pg) => pg.stream(sql, &[]).map(<[_]>::len),
        Connection::MySql(mysql) => mysql.stream(sql, &[]).map(<[_]>::len),
        Connection::MariaDb(maria) => maria.stream(sql, &[]).map(<[_]>::len),
        Connection::SqlServer(tds) => tds.stream(sql, &[]).map(<[_]>::len),
        Connection::Sqlite(sqlite) => sqlite.stream(sql, Vec::new()).map(<[_]>::len),
    }
}

/// The next row of the parked walk as the whole number it holds, or `None` once
/// the walk has ended.
///
/// One column is read per step against the description the connection is still
/// holding, which is the decode `Core\Db\Stream` performs per `advance()`: §
/// 9's type map is read off a column, and a walk that had forgotten its
/// description could not answer a row at all.
///
/// # Errors
///
/// Whatever the driver's own `stream_next_row` answered.
fn next(conn: &mut Connection) -> io::Result<Option<i64>> {
    match conn {
        Connection::Postgres(pg) => {
            let Some(row) = pg.stream_next_row()? else {
                return Ok(None);
            };
            let columns = pg
                .stream_columns()
                .expect("an open walk describes its columns");
            Ok(Some(whole(columns[0].decode(row.column(0)?)?)))
        }
        Connection::MySql(mysql) => {
            let Some(row) = mysql.stream_next_row()? else {
                return Ok(None);
            };
            let columns = mysql
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            Ok(Some(whole(nvs_db::mysql::decode(&columns[0], cell)?)))
        }
        Connection::MariaDb(maria) => {
            let Some(row) = maria.stream_next_row()? else {
                return Ok(None);
            };
            let columns = maria
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            Ok(Some(whole(nvs_db::mysql::decode(&columns[0], cell)?)))
        }
        Connection::SqlServer(tds) => {
            let Some(row) = tds.stream_next_row()? else {
                return Ok(None);
            };
            let columns = tds
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.column(0).expect("the row has the column it selected");
            Ok(Some(whole(nvs_db::tds::decode_column(&columns[0], cell)?)))
        }
        Connection::Sqlite(sqlite) => {
            let Some(cells) = sqlite.stream_next_row()? else {
                return Ok(None);
            };
            // This driver answers in its own vocabulary rather than in the
            // type map's values: there is no wire and nothing was encoded, so the cell is
            // the integer SQLite is holding.
            match cells.first().expect("the row has the column it selected") {
                SqliteValue::Int(n) => Ok(Some(*n)),
                other => panic!("the counting statement selected an integer: {other:?}"),
            }
        }
    }
}

/// A decoded cell as the type map's `int`.
///
/// Both signed rows of the type table are accepted because two of these
/// backends describe a counted series as unsigned, and which one a server
/// chooses is not what any case here is asserting.
fn whole(cell: Option<OwnedValue>) -> i64 {
    let owned = cell.expect("the counting statement's column is never NULL");
    let cell = owned.get();
    cell.as_int()
        .or_else(|| cell.as_uint().and_then(|n| i64::try_from(n).ok()))
        .expect("the cast makes every backend's column an `int`")
}

/// How many rows the parked walk has handed back so far, off the walk's own
/// trace event.
///
/// **This is what tells a walk from a buffer at this layer.** The count is
/// raised where a row is *read*, so a driver that had read the result set into
/// memory to answer the first step would report every row of it before the
/// second step was asked for. `rule:observability/a-query-is-a-trace-event` owns the span itself.
fn counted(conn: &Connection) -> u64 {
    let span = match conn {
        Connection::Postgres(pg) => pg.stream_span(),
        Connection::MySql(mysql) => mysql.stream_span(),
        Connection::MariaDb(maria) => maria.stream_span(),
        Connection::SqlServer(tds) => tds.stream_span(),
        Connection::Sqlite(sqlite) => sqlite.stream_span(),
    };
    span.expect("an open walk files a span").rows()
}

/// Abandons the parked walk, as a program that stopped reading its rows does.
fn end_stream(conn: &mut Connection) {
    match conn {
        Connection::Postgres(pg) => pg.end_stream(),
        Connection::MySql(mysql) => mysql.end_stream(),
        Connection::MariaDb(maria) => maria.end_stream(),
        Connection::SqlServer(tds) => tds.end_stream(),
        Connection::Sqlite(sqlite) => sqlite.end_stream(),
    }
}

/// Runs [`PROBE`] and reads whatever it answered, which is the second statement
/// `rule:core-classes/db-streaming` refuses while a walk is open.
///
/// **Read to its end rather than dropped**, because the answer is only half the
/// question: a case that goes on to assert the connection is idle needs the
/// probe's own result set gone, and one driver's rows have no `Drop` that would
/// drain them.
///
/// # Errors
///
/// Whatever the driver's own `query` answered — the refusal
/// [`names_both_fixes`] reads.
fn probe(conn: &mut Connection) -> io::Result<()> {
    macro_rules! drained {
        ($rows:expr) => {{
            let mut rows = $rows?;
            while rows.next_row()?.is_some() {}
            Ok(())
        }};
    }

    match conn {
        Connection::Postgres(pg) => drained!(pg.query(PROBE, &[])),
        Connection::MySql(mysql) => drained!(mysql.query(PROBE, &[])),
        Connection::MariaDb(maria) => drained!(maria.query(PROBE, &[])),
        Connection::SqlServer(tds) => drained!(tds.query(PROBE, &[])),
        Connection::Sqlite(sqlite) => {
            let mut rows = sqlite.query(PROBE, Vec::new())?;
            while rows.next_row().is_some() {}
            Ok(())
        }
    }
}

/// Whether a refusal names the fixes `rule:core-classes/db-streaming` requires
/// of it: read the rows with `query`, or open a `{ shared: false }` connection.
///
/// One wording for every driver: SQLite, which has no stream object underneath
/// it at all (`rule:core-classes/db-connection-busy-state`), returns `pg.rs`'s
/// `second_statement` like the four drivers with a wire, so the developer who
/// reaches one reads the same sentence whatever the database is.
fn names_both_fixes(refusal: &str) -> bool {
    refusal.contains("`query` instead of `queryEach`") && refusal.contains("{ shared: false }")
}

/// Asserts a driver that answered no walk refused in the shape the goal's
/// § *Standing decisions* records.
///
/// **A buffer is never the fallback**: a driver whose protocol cannot park a
/// read throws naming itself and `query`, so a program is told which member to
/// reach for instead. SQLite is the one driver that takes no refusal at all —
/// its walk is a pinned pool thread rather than a message boundary, which is
/// the user's call — so a refusal from it fails here rather than being read as
/// this fallback.
fn recorded_refusal(driver: Driver, refused: &io::Error) {
    assert_ne!(
        driver,
        Driver::Sqlite,
        "SQLite streams on a pinned thread and has no recorded refusal: {refused}"
    );
    let refusal = refused.to_string();
    assert!(
        refusal.contains(driver.display_name()) && refusal.contains("query"),
        "a driver that cannot park a read names itself and the member to reach for: {refusal}"
    );
}

/// The statement that asks `driver` what it calls itself, in its own spelling.
///
/// Each one is the narrowest question the backend answers, so what comes back
/// is the version and not a banner around it: PostgreSQL's own
/// `server_version` setting, which is the string its startup already sent;
/// MySQL's and MariaDB's `version()`; SQL Server's `ProductVersion`, which
/// carries a fourth component `LOGINACK` has no room for
/// (`rule:core-classes/server-version-is-what-the-server-said`); and the library version SQLite
/// links against, which is a property of this binary either way.
fn asking_for_the_version(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => "select current_setting('server_version') as v",
        Driver::MySql | Driver::MariaDb => "select version() as v",
        Driver::SqlServer => "select cast(serverproperty('ProductVersion') as nvarchar(128)) as v",
        Driver::Sqlite => "select sqlite_version() as v",
    }
}

/// What this server answers when asked for its version.
///
/// Read through a walk because [`next`]'s ladder is already written for one:
/// the cell is decoded against the description the connection is holding, at
/// the text row of `rule:core-classes/db-column-types`'s type map rather than
/// the integer one. The walk is
/// abandoned rather than drained, which is what leaves the connection idle for
/// whatever a case does next.
///
/// # Errors
///
/// Whatever the driver answered to the statement or the step.
fn reported_version(conn: &mut Connection) -> io::Result<String> {
    let asked = asking_for_the_version(conn.driver());
    stream(conn, asked)?;

    let reported = match conn {
        Connection::Postgres(pg) => {
            let row = pg
                .stream_next_row()?
                .expect("the version statement answers a row");
            let columns = pg
                .stream_columns()
                .expect("an open walk describes its columns");
            text(columns[0].decode(row.column(0)?)?)
        }
        Connection::MySql(mysql) => {
            let row = mysql
                .stream_next_row()?
                .expect("the version statement answers a row");
            let columns = mysql
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            text(nvs_db::mysql::decode(&columns[0], cell)?)
        }
        Connection::MariaDb(maria) => {
            let row = maria
                .stream_next_row()?
                .expect("the version statement answers a row");
            let columns = maria
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            text(nvs_db::mysql::decode(&columns[0], cell)?)
        }
        Connection::SqlServer(tds) => {
            let row = tds
                .stream_next_row()?
                .expect("the version statement answers a row");
            let columns = tds
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.column(0).expect("the row has the column it selected");
            text(nvs_db::tds::decode_column(&columns[0], cell)?)
        }
        Connection::Sqlite(sqlite) => {
            let cells = sqlite
                .stream_next_row()?
                .expect("the version statement answers a row");
            match cells.first().expect("the row has the column it selected") {
                SqliteValue::Text(reported) => reported.clone(),
                other => panic!("the version statement selected text: {other:?}"),
            }
        }
    };

    end_stream(conn);
    Ok(reported)
}

/// A decoded cell as the type map's `tainted string`.
fn text(cell: Option<OwnedValue>) -> String {
    let cell = cell.expect("the version statement's column is never NULL");
    String::from(
        cell.get()
            .as_text()
            .expect("a version column is one of the type map's text families"),
    )
}

/// Whether the version the connection kept is the one this server reports.
///
/// **Not one comparison, because the handshake and the statement do not always
/// hand over the same string** — and where they differ,
/// `rule:core-classes/server-version-is-what-the-server-said` makes the handshake's word the
/// answer, so the difference is what this has to know rather than work around.
/// A MariaDB greeting prefixes the version with `5.5.5-`, which is how a server
/// too new for MySQL's version field says so, and the statement answers the
/// same string without it. SQL Server's `ProductVersion` spells a fourth
/// component onto the triple `LOGINACK` sent. Everywhere else the two are the
/// same string, and containment is then equality.
fn kept_is_the_reported_one(driver: Driver, kept: &str, reported: &str) -> bool {
    match driver {
        Driver::MariaDb => kept.ends_with(reported),
        _ => reported.contains(kept),
    }
}

/// `rule:core-classes/db-streaming`'s *both members answer on all five drivers*, asserted on
/// whichever one this process was pointed at.
///
/// The rows are read back as well as counted, because a walk that answered the
/// same row three times, or the rows of the result set before it, would count
/// correctly and be wrong in the one way a stream can be: what it hands back is
/// the statement's own rows, in the server's order.
#[test]
fn stream_answers_on_every_driver_or_names_its_recorded_refusal() {
    let Some(mut conn) = leg() else {
        return;
    };
    let driver = conn.driver();

    let described = match stream(&mut conn, &counting(driver, 3)) {
        Ok(described) => described,
        Err(refused) => return recorded_refusal(driver, &refused),
    };
    assert_eq!(described, 1, "the walk describes the column it selected");

    let mut seen = Vec::new();
    while let Some(n) = next(&mut conn).expect("the walk advanced") {
        seen.push(n);
    }
    assert_eq!(seen, [1, 2, 3], "the walk answers the statement's own rows");
    assert_eq!(
        conn.state(),
        State::Idle,
        "a drained walk left the connection unpoolable"
    );
    probe(&mut conn).expect("a drained walk left the connection able to run a statement");
}

/// The member's one promise, measured where a driver could break it: a walk
/// over a result set of any size reads **one row per step**.
///
/// **Asserted by counting the rows the connection has read, at every step**,
/// rather than by reading the last one: a driver that had drained the result
/// set into memory to answer the first step would answer every row correctly
/// and hold the whole set while doing it, which is precisely what `query`
/// already does and what this member exists not to. The busy state is the
/// second half of the same measurement — a connection whose rows are all in
/// memory has nothing left to hold the wire for, so one that is still
/// `Streaming` a row at a time is one whose rows are still on the server.
///
/// [`ROWS`] rows rather than three, because the number the answer must not
/// depend on is the result set's size.
#[test]
fn stream_holds_one_row_and_not_the_result_set_on_every_driver() {
    let Some(mut conn) = leg() else {
        return;
    };
    let driver = conn.driver();
    let Ok(_) = stream(&mut conn, &counting(driver, ROWS)) else {
        // The refusal is one case's assertion and not three; the case above
        // owns its shape.
        return;
    };

    for expected in 1..=ROWS {
        let n = next(&mut conn)
            .expect("the walk advanced")
            .expect("a walk with rows left answers one");
        assert_eq!(
            n, expected,
            "the walk answers the rows in the server's order"
        );
        assert_eq!(
            counted(&conn),
            u64::try_from(expected).expect("a row ordinal is a count"),
            "the connection has read as many rows as the walk was stepped, so nothing read the \
             result set ahead of it"
        );
        assert_eq!(
            conn.state(),
            State::Streaming,
            "a walk with rows left to read freed the connection"
        );
    }

    assert!(
        next(&mut conn).expect("the walk ended").is_none(),
        "the walk ends where the statement's rows do"
    );
    assert_eq!(
        counted(&conn),
        u64::try_from(ROWS).expect("a row count is a count"),
        "the span counts every row the walk produced"
    );
    assert_eq!(
        conn.state(),
        State::Idle,
        "a drained walk left the connection unpoolable"
    );
}

/// `rule:core-classes/db-statement-members`'s uniform busy rule: a statement
/// attempted on a streaming connection is refused on every driver, including
/// the one whose protocol could carry it.
///
/// The refusal is `nvs-db`'s `io::Error` here rather than the `LogicError`
/// `Core\Db` re-words it as — `rule:core-classes/db-connection-busy-state` owns that seam — and what is
/// asserted is the pair of facts a program depends on: the wording names both
/// fixes, and the connection is left streaming rather than poisoned, so the
/// walk the caller interrupted is still there to finish.
#[test]
fn a_second_statement_on_a_streaming_connection_is_a_logic_error_on_every_driver() {
    let Some(mut conn) = leg() else {
        return;
    };
    let driver = conn.driver();
    let Ok(_) = stream(&mut conn, &counting(driver, 3)) else {
        return;
    };
    assert_eq!(
        conn.state(),
        State::Streaming,
        "an open walk holds the connection"
    );

    let refused = probe(&mut conn).expect_err("a second statement is refused while a walk is open");
    assert!(
        names_both_fixes(&refused.to_string()),
        "the refusal names both of the busy connection's fixes: {refused}"
    );
    assert_eq!(
        conn.state(),
        State::Streaming,
        "a refused statement wrote nothing, so the walk under it is still readable"
    );
    assert_eq!(
        next(&mut conn)
            .expect("the walk advanced")
            .expect("a walk with rows left answers one"),
        1,
        "the refusal cost the walk none of its rows"
    );

    end_stream(&mut conn);
    assert_eq!(
        conn.state(),
        State::Idle,
        "an abandoned walk left the connection unpoolable"
    );
    probe(&mut conn).expect("an ended walk left the connection able to run a statement");
}

/// How long the statement a deadline interrupts would run if nothing
/// cancelled it, in seconds.
///
/// Three times [`DEADLINE`], so a settle that returned only because the
/// statement ended by itself is past the bound this case asserts.
const SLEEP: u64 = 30;

/// How long a statement runs before the deadline under it fires.
const INTERRUPTED_AFTER: Duration = Duration::from_millis(200);

/// `rule:concurrency/a-deadline-bounds-the-cancel-not-the-return`'s cancel:
/// a statement whose deadline fires mid-run is cancelled through the
/// driver's own mechanism, and the connection reads back to a boundary.
///
/// The statement sleeps for [`SLEEP`] seconds and the deadline fires after
/// [`INTERRUPTED_AFTER`]. A settle that came back before [`DEADLINE`] did so
/// because the server stopped the statement, so the cancel reached it. The
/// connection is then `Idle`, poolable, and runs the next statement.
///
/// **Every wire driver's leg asserts.** SQLite stops the statement in the
/// engine and has nothing to settle.
#[test]
fn a_deadline_cancels_a_running_statement_through_the_driver() {
    let Some(mut conn) = cancelling_leg() else {
        return;
    };
    interrupt(&mut conn);

    let started = Instant::now();
    conn.settle(started + DEADLINE)
        .expect("the cancel reached the server and the wire read back to a boundary");
    assert!(
        started.elapsed() < DEADLINE,
        "the settle waited for the statement to end by itself"
    );
    assert_eq!(conn.state(), State::Idle, "a settled connection is idle");
    assert!(conn.is_poolable(), "a settled connection may be pooled");
    probe(&mut conn).expect("a settled connection runs the next statement");
}

/// The wait `Core\Db` puts after a cancel, through the pool a request
/// releases its connection to.
///
/// `nvs_stdlib::db::settle_interrupted` is what every statement member calls
/// once its read fails, with the `timeout` the program's `connect` named. A
/// connection that settles inside it is released to the pool, and the next
/// lease takes it back and runs a statement on it.
#[test]
fn a_cancelled_connection_returns_to_the_pool_in_a_known_state() {
    let Some(mut conn) = cancelling_leg() else {
        return;
    };
    interrupt(&mut conn);

    let started = Instant::now();
    assert!(
        nvs_stdlib::db::settle_interrupted(&mut conn, DEADLINE),
        "the cancel reached the server and the wire read back to a boundary"
    );
    assert!(
        started.elapsed() < DEADLINE,
        "the settle waited for the statement to end by itself"
    );
    assert_eq!(conn.state(), State::Idle, "a settled connection is idle");

    let mut back = released_and_taken("a-cancelled-connection", conn)
        .expect("a settled connection rejoins the pool");
    probe(&mut back).expect("the pooled connection runs the next statement");
}

/// The other end of the same wait: a connection that does not settle inside
/// its `timeout` stays poisoned, and the release closes it.
///
/// A timeout of one nanosecond has passed before the cancel can be sent, so
/// this is the connection that missed it whatever the server does.
#[test]
fn a_connection_that_misses_its_timeout_after_a_cancel_is_closed_and_not_returned() {
    let Some(mut conn) = cancelling_leg() else {
        return;
    };
    interrupt(&mut conn);

    assert!(
        !nvs_stdlib::db::settle_interrupted(&mut conn, Duration::from_nanos(1)),
        "a connection settled inside a timeout that had already passed"
    );
    assert_eq!(
        conn.state(),
        State::Poisoned,
        "a connection that missed its timeout is still mid-statement"
    );
    assert!(
        !conn.is_poolable(),
        "a poisoned connection may not be pooled"
    );
    assert!(
        released_and_taken("a-connection-that-missed-its-timeout", conn).is_none(),
        "the pool handed back a connection that never settled"
    );
}

/// This process's connection when the harness pointed it at a driver whose
/// cancel is built, and `None` on every other leg.
///
/// SQLite stops the statement in the engine and leaves the connection idle,
/// so it has nothing to settle.
fn cancelling_leg() -> Option<Connection> {
    leg().filter(|conn| !matches!(conn, Connection::Sqlite(_)))
}

/// Starts a statement [`SLEEP`] seconds long on `conn` and lets a deadline
/// [`INTERRUPTED_AFTER`] away stop the read, leaving the connection poisoned
/// mid-statement.
fn interrupt(conn: &mut Connection) {
    macro_rules! stopped {
        ($started:expr) => {
            match $started {
                Ok(mut rows) => loop {
                    match rows.next_row() {
                        Ok(Some(_)) => {}
                        Ok(None) => {
                            panic!("a statement {SLEEP}s long finished inside its deadline")
                        }
                        Err(stopped) => break stopped,
                    }
                },
                Err(stopped) => stopped,
            }
        };
    }

    conn.set_deadline(Some(Instant::now() + INTERRUPTED_AFTER))
        .expect("a driver with a wire takes a deadline");
    let interrupted = match conn {
        Connection::Postgres(pg) => stopped!(pg.query(&format!("select pg_sleep({SLEEP})"), &[])),
        Connection::MySql(my) => stopped!(my.query(&format!("select sleep({SLEEP})"), &[])),
        Connection::MariaDb(maria) => {
            stopped!(maria.query(&format!("select sleep({SLEEP})"), &[]))
        }
        Connection::SqlServer(tds) => {
            stopped!(tds.query(&format!("waitfor delay '00:00:{SLEEP:02}'"), &[]))
        }
        _ => unreachable!("`cancelling_leg` opened a driver whose cancel is built"),
    };
    assert_eq!(
        interrupted.kind(),
        io::ErrorKind::TimedOut,
        "the deadline stopped the read: {interrupted}"
    );
    assert_eq!(
        conn.state(),
        State::Poisoned,
        "an interrupted read leaves the wire mid-statement"
    );
}

/// Releases `conn` to this thread's pool under `key`, as a request's teardown
/// does, and takes back whatever the next lease under that key is handed.
fn released_and_taken(key: &str, conn: Connection) -> Option<Connection> {
    let ticket = Ticket::for_settings(key.to_owned(), None, PoolBounds::DEFAULT);
    let lease = pool::admit(ticket.clone()).expect("an empty pool grants a slot");
    pool::release(lease, Instant::now(), Box::new(conn));
    let again = pool::admit(ticket).expect("the release gave the slot back");
    let taken = pool::take(&again, Instant::now())?;
    Some(
        *taken
            .into_any()
            .downcast::<Connection>()
            .expect("the pool holds the connection this case released"),
    )
}

/// `rule:core-classes/server-version-is-what-the-server-said`'s member, asserted where the string
/// can be wrong: against the server that produced it.
///
/// **Both halves of the sentence are the assertion**, and the in-crate tests
/// beside each driver's handshake can only reach the first. That a field holds
/// what a recorded byte string put there is what those prove; that the field
/// holds what *this* server said is what only a leg can, because a driver
/// reading the wrong field of a real greeting — a protocol version, a build
/// number, the empty string — passes a recorded case written from the same
/// misreading.
///
/// **The connection is idle throughout**, which is the rule's other half, that
/// no driver issues a statement to learn the version: a
/// member that answered by asking would leave a statement's worth of state
/// behind it, and one that answers from memory cannot.
// covers: Core\Db\Connection::serverVersion
#[test]
fn server_version_answers_what_the_connection_kept() {
    let Some(mut conn) = leg() else {
        return;
    };
    let driver = conn.driver();

    let kept = String::from(conn.server_version());
    assert!(
        !kept.is_empty(),
        "every driver answers a version, and {} answered nothing",
        driver.display_name()
    );
    assert_eq!(
        conn.state(),
        State::Idle,
        "reading the version ran a statement"
    );

    let reported = reported_version(&mut conn).expect("the server answers what it calls itself");
    assert!(
        kept_is_the_reported_one(driver, &kept, &reported),
        "the connection kept `{kept}`, and {} reports `{reported}`",
        driver.display_name()
    );
}

/// `Core\Db`'s `streamAs<T>`: the walk above at the class its call site wrote,
/// on both spellings of `Core\Db\Queryable`.
///
/// **The one promise of this member no leg can vary**, which is why it is
/// asserted without one while every case above needs a server: what a row
/// *becomes* is decided while compiling, out of the type argument, so a driver
/// has no say in it at all. The rows themselves are
/// `tests/conformance/core/db-query-each-as-answers-the-class-it-was-written-with.nvst`,
/// which runs the whole member against SQLite, and the walk under them is the
/// `stream` this file already asserts on all five drivers —
/// `rule:core-classes/db-statement-members` gives the two members one statement, so there is no second walk for a leg to prove.
///
/// **Three rosters and not one**, because a member that loses any of them
/// compiles: without the [`CoreTy::Written`] the call site's class is never
/// asked for, without the `WRITTEN_CLASS_MEMBERS` row it is never *emitted*,
/// and without the generic declaration the answer cannot be written down in
/// source at all.
// covers: Core\Db\Connection::queryEachAs
#[test]
fn stream_as_answers_rows_at_the_class_it_was_written_with() {
    use nvs_stdlib::registry::{self, CoreTy};

    const STREAM: &str = r"Core\Db\Stream";
    const ROW: &str = r"Core\Db\Row";

    for owner in [r"Core\Db\Connection", r"Core\Db\Transaction"] {
        let class = registry::class(owner).expect("`Core\\Db`'s class is registered");
        let answers = |member: &str| {
            class
                .members()
                .find(|row| row.name == member)
                .unwrap_or_else(|| panic!("`{owner}::{member}` is registered"))
                .return_ty
        };

        assert!(
            matches!(
                answers("queryEachAs"),
                CoreTy::InstanceAt(name, [CoreTy::Written("T")]) if name == STREAM
            ),
            "`{owner}::queryEachAs` answers the walk at the written type, and answers {:?}",
            answers("queryEachAs")
        );
        assert!(
            matches!(
                answers("queryEach"),
                CoreTy::InstanceAt(name, [CoreTy::Instance(element)])
                    if name == STREAM && *element == ROW
            ),
            "`{owner}::queryEach` answers the same walk with its element fixed, and answers {:?}",
            answers("queryEach")
        );
        assert!(
            registry::WRITTEN_CLASS_MEMBERS.contains(&(owner, "queryEachAs")),
            "`{owner}::queryEachAs` is keyed by its declaring class, so a call through a `$tx` \
             keeps the class its call site wrote"
        );
    }

    assert_eq!(
        registry::class_type_params(STREAM),
        Some(&["T"][..]),
        "`{STREAM}` is one generic walk and not two classes"
    );
    assert!(
        matches!(registry::iterable_element(STREAM), Some(CoreTy::Var("T"))),
        "a walk yields what it was opened to build, which is its own type argument"
    );
}

/// `rule:types/decimal`'s bound where a real server is what renders the
/// number: a `NUMERIC(30,10)` column holds values a `decimal` does not, and
/// reading one **throws naming the column** rather than handing back a
/// narrower number that looks right.
///
/// **PostgreSQL alone, and that is not a missing leg.** `NUMERIC(30,10)` is
/// the column type the `decimal` row of `rule:core-classes/db-column-types` is
/// specified against, and the other four
/// backends spell their own; what this case adds over
/// `nvs_stdlib::db::column`'s own
/// `a_numeric_30_10_value_past_decimals_range_throws_rather_than_truncating`
/// is that the rendering is the **server's** rather than a test's — a driver
/// that agreed with this repository about what PostgreSQL writes, and was
/// wrong, passes the unit test and fails here.
///
/// Both columns are read from one row, because a refusal that fired on every
/// `NUMERIC` would look identical on the wide one alone.
#[test]
fn a_numeric_30_10_postgres_column_throws_on_read_rather_than_truncating() {
    /// Two `NUMERIC(30,10)` values the server renders in full: one a
    /// `decimal` holds, and one past its 96-bit mantissa.
    const WIDE: &str = "select 1234567890.1234567890::numeric(30,10) as fits, \
                        12345678901234567890.1234567890::numeric(30,10) as total";

    let Some(mut conn) = leg() else {
        return;
    };
    let Connection::Postgres(pg) = &mut conn else {
        return;
    };

    let mut answered = pg.query(WIDE, &[]).expect("the server ran the statement");
    let columns = answered.columns().to_vec();
    let row = answered
        .next_row()
        .expect("the row arrived")
        .expect("the statement selects one row");
    while answered.next_row().expect("the result set ended").is_some() {}

    let fits = columns[0]
        .scalar(row.column(0).expect("the row has its first column"))
        .expect("a value inside the bound is read rather than refused");
    assert!(
        matches!(fits, nvs_db::PgScalar::Decimal(number) if number.to_string() == "1234567890.1234567890"),
        "a `NUMERIC` a `decimal` holds keeps every digit the server wrote, and read {fits:?}"
    );

    let refused = columns[1]
        .scalar(row.column(1).expect("the row has its second column"))
        .expect_err("a `NUMERIC` past a `decimal`'s mantissa is refused rather than narrowed")
        .to_string();
    assert!(
        refused.contains("total") && refused.contains("narrows"),
        "the refusal names the column and what fixes it, and said: {refused}"
    );
    assert!(
        !refused.contains("1234567890"),
        "no refusal carries the value — `PgColumn::malformed`'s reason — and said: {refused}"
    );
}

/// The statement that reads one bound `Instant` back as its UTC civil time with
/// six fraction digits, in `driver`'s own spelling.
///
/// The server casts the bound text to its own zone-carrying type, or to
/// `DATETIME(6)` on the two that have none, and formats it again. So the text
/// that comes back is the server's reading of the bind and not the bind itself.
/// SQLite has no time type, so its leg reads back the text it stored.
fn instant_read_back(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => {
            "select to_char(($1::timestamptz) at time zone 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') as t"
        }
        Driver::MySql | Driver::MariaDb => {
            "select date_format(cast(? as datetime(6)), '%Y-%m-%d %H:%i:%s.%f') as t"
        }
        Driver::SqlServer => {
            "select convert(nvarchar(30), cast(switchoffset(cast(@p1 as datetimeoffset(6)), \
             '+00:00') as datetime2(6)), 121) as t"
        }
        Driver::Sqlite => "select ? as t",
    }
}

/// The first column of [`instant_read_back`]'s one row, with `micros` bound
/// through the driver's own `encode_instant`.
///
/// # Errors
///
/// Whatever the driver answered to the bind, the statement or the step.
fn instant_text_back(conn: &mut Connection, micros: i64) -> io::Result<String> {
    let sql = instant_read_back(conn.driver());
    let read = match conn {
        Connection::Postgres(pg) => {
            let bound = nvs_db::pg::encode_instant(micros)?;
            pg.stream(sql, &[bound.as_deref()])?;
            let row = pg.stream_next_row()?.expect("the statement answers a row");
            let columns = pg
                .stream_columns()
                .expect("an open walk describes its columns");
            text(columns[0].decode(row.column(0)?)?)
        }
        Connection::MySql(mysql) => {
            let bound = nvs_db::mysql::encode_instant(micros)?;
            mysql.stream(sql, &[bound.as_deref()])?;
            let row = mysql
                .stream_next_row()?
                .expect("the statement answers a row");
            let columns = mysql
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            text(nvs_db::mysql::decode(&columns[0], cell)?)
        }
        Connection::MariaDb(maria) => {
            let bound = nvs_db::mysql::encode_instant(micros)?;
            maria.stream(sql, &[bound.as_deref()])?;
            let row = maria
                .stream_next_row()?
                .expect("the statement answers a row");
            let columns = maria
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.value(0).expect("the row has the column it selected");
            text(nvs_db::mysql::decode(&columns[0], cell)?)
        }
        Connection::SqlServer(tds) => {
            let bound = nvs_db::tds::encode_instant(micros)?;
            tds.stream(sql, &[bound.as_deref()])?;
            let row = tds.stream_next_row()?.expect("the statement answers a row");
            let columns = tds
                .stream_columns()
                .expect("an open walk describes its columns");
            let cell = row.column(0).expect("the row has the column it selected");
            text(nvs_db::tds::decode_column(&columns[0], cell)?)
        }
        Connection::Sqlite(sqlite) => {
            let bound = nvs_db::sqlite::encode_instant(micros)?;
            sqlite.stream(sql, vec![bound])?;
            let cells = sqlite
                .stream_next_row()?
                .expect("the statement answers a row");
            match cells.first().expect("the row has the column it selected") {
                SqliteValue::Text(read) => read.clone(),
                other => panic!("an `Instant` binds as text on SQLite: {other:?}"),
            }
        }
    };
    end_stream(conn);
    Ok(read)
}

/// `rule:core-classes/db-parameters`: an `Instant` binds as UTC with
/// microseconds, and the server reads the same moment back, to the
/// microsecond, on whichever driver this process was pointed at.
///
/// A moment before 1970 is bound as well, because its fraction is where a
/// rounding toward zero would show.
// covers: Core\Db\Connection::query
#[test]
fn an_instant_binds_and_reads_back_on_this_server() {
    let Some(mut conn) = leg() else {
        return;
    };
    let driver = conn.driver();
    for (micros, utc) in [
        // 2026-12-09 10:11:12.123456 UTC.
        (1_796_811_072_123_456, "2026-12-09 10:11:12.123456"),
        (-1_500_000, "1969-12-31 23:59:58.500000"),
    ] {
        let read = instant_text_back(&mut conn, micros).expect("the server reads the bind");
        assert!(
            read.starts_with(utc),
            "{} read the `Instant` bound as {utc} back as `{read}`",
            driver.display_name()
        );
    }
}
