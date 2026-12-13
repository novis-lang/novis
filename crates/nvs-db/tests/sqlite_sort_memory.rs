//! What SQLite holds in memory while one statement sorts, groups or removes duplicates from far
//! more rows than its caches, on the bundled build this crate links.
//!
//! The bound these cases measure: a connection's page caches and its sorter's buffer, with every
//! larger sort and temporary b-tree written to a temporary file. Each case sets SQLite's process-wide `hard_heap_limit` below the
//! data the statement reads, so a statement that held its rows in memory fails with an
//! out-of-memory error. The limit is process-wide, so this file is a test binary of its own.

use rusqlite::Connection;

/// SQLite's whole heap, for every connection in this process.
const HEAP_LIMIT: i64 = 8 * 1024 * 1024;
/// Rows of `ROW_BYTES` each: about 25 MB, three times `HEAP_LIMIT`.
const ROWS: i64 = 100_000;
const ROW_BYTES: i64 = 256;

fn filled(name: &str) -> (nvs_repo::Scratch, Connection) {
    let scratch = nvs_repo::scratch(name);
    let connection = Connection::open(scratch.join("big.sqlite")).expect("open");
    connection
        .execute_batch(&format!(
            "CREATE TABLE t(id INTEGER PRIMARY KEY, grp INTEGER, body BLOB);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {ROWS})
             INSERT INTO t(grp, body) SELECT i % 50000, randomblob({ROW_BYTES}) FROM n;"
        ))
        .expect("fill");
    let limit: i64 = connection
        .query_row(
            &format!("PRAGMA hard_heap_limit = {HEAP_LIMIT}"),
            [],
            |row| row.get(0),
        )
        .expect("limit");
    assert_eq!(limit, HEAP_LIMIT);
    (scratch, connection)
}

/// Steps through every row `sql` returns and gives their count.
fn count(connection: &Connection, sql: &str) -> rusqlite::Result<i64> {
    let mut statement = connection.prepare(sql)?;
    let mut rows = statement.query([])?;
    let mut n = 0;
    while rows.next()?.is_some() {
        n += 1;
    }
    Ok(n)
}

/// One test, so one connection is open at a time: three cases side by side share the one limit,
/// and each statement holds a few MB of it.
#[test]
fn a_sort_a_group_by_and_a_distinct_over_three_times_the_heap_limit_complete_under_it() {
    let (_scratch, connection) = filled("sqlite-sort-memory");

    let big = 2 * HEAP_LIMIT;
    let error = connection
        .query_row(&format!("SELECT length(randomblob({big}))"), [], |row| {
            row.get::<_, i64>(0)
        })
        .expect_err("one value twice the limit does not fit under it");
    assert_eq!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::OutOfMemory),
        "{error}"
    );

    assert_eq!(
        count(&connection, "SELECT id, body FROM t ORDER BY body").unwrap(),
        ROWS
    );
    let groups = "SELECT grp, max(body) FROM t GROUP BY grp ORDER BY grp";
    assert_eq!(count(&connection, groups).unwrap(), 50_000);
    assert_eq!(
        count(&connection, "SELECT DISTINCT body FROM t").unwrap(),
        ROWS
    );
}
