//! The queue worker's debug snapshot of its queues
//! (`rule:testing/the-schedule-and-the-queues-are-snapshots`).
//!
//! A running server's worker writes a [`Queue`] record with each queue's pending, due, failed and
//! dead-letter counts and its newest [`spool::QUEUE_DEAD_MAX`] dead-letter jobs. Any worker of a
//! connection may write it, and at most one asks each [`EVERY`]: the first worker whose turn finds
//! the minute over takes it. The record is written only when a count changed since the last one,
//! and the dead-letter rows are read only then.
//!
//! **Nothing is read where the server keeps no debug records.** [`spool::server_records_open`] is
//! asked first, so `nvs run`, and a server with `[debug] store` off, send no statement.
//!
//! **A failed read does not stop the worker.** The snapshot is a debug record, so a statement it
//! sends that fails is reported once on standard error, and the next minute asks again. The jobs
//! go on being claimed.
//!
//! **What it spends:** per connection, one entry with the last counts, O(queues). Per minute,
//! where the store is on, one [`nvs_stdlib::queue::SNAPSHOT_POSTGRES`] read, and when a count
//! changed one [`nvs_stdlib::queue::SNAPSHOT_DEAD_POSTGRES`] read per queue with dead-letter jobs.

use std::io;
use std::time::{Duration, Instant};

use nvs_runtime::spool::{self, DeadJob, Queue, QueueState, Record};
use parking_lot::Mutex;

use super::{Dialect, Framed, Wire, borrowed, millis};

/// How often one connection's queues are counted.
pub(super) const EVERY: Duration = Duration::from_secs(60);

/// What a connection's last snapshot found, and when its workers last counted.
struct Watch {
    /// The `[db.<name>]` block.
    connection: String,
    /// When a worker last counted, or `None` before the first count.
    asked: Option<Instant>,
    /// The counts the last record listed, with no dead-letter jobs, or `None` before it.
    counts: Option<Vec<QueueState>>,
    /// Whether a failed read was reported, so it is reported once.
    reported: bool,
}

/// One entry per connection a worker of this process counted. A `Vec` because a server names few
/// queue connections, and a `static` because every core's workers share the minute. The long idle
/// empties it (`nvs_runtime::long_idle`), so a connection a reload no longer names does not stay.
/// The next count of each connection then writes its snapshot again.
static WATCHES: Mutex<Vec<Watch>> = Mutex::new(Vec::new());

/// Empties [`WATCHES`].
fn free_watches() {
    drop(std::mem::take(&mut *WATCHES.lock()));
}

/// Writes the snapshot of `connection`'s queues when its minute is over and a count changed.
pub(super) fn write_if_due(conn: &mut Wire, connection: &str) {
    if !spool::server_records_open() {
        return;
    }
    let now = Instant::now();
    let before = {
        let mut watches = WATCHES.lock();
        let at = match watches.iter().position(|w| w.connection == connection) {
            Some(at) => at,
            None => {
                static REGISTERED: std::sync::Once = std::sync::Once::new();
                REGISTERED.call_once(|| nvs_runtime::long_idle::register(free_watches));
                watches.push(Watch {
                    connection: connection.to_owned(),
                    asked: None,
                    counts: None,
                    reported: false,
                });
                watches.len() - 1
            }
        };
        let watch = &mut watches[at];
        if watch.asked.is_some_and(|asked| now < asked + EVERY) {
            return;
        }
        watch.asked = Some(now);
        watch.counts.clone()
    };
    match read(conn, nvs_stdlib::queue::now_millis(), before.as_deref()) {
        Ok(None) => {}
        Ok(Some(queues)) => {
            let counts = queues
                .iter()
                .map(|queue| QueueState {
                    dead_jobs: Vec::new(),
                    ..queue.clone()
                })
                .collect();
            if let Some(watch) = WATCHES
                .lock()
                .iter_mut()
                .find(|w| w.connection == connection)
            {
                watch.counts = Some(counts);
            }
            spool::server_record(Record::Queue(Queue {
                connection: connection.to_owned(),
                queues,
            }));
        }
        Err(err) => {
            let mut watches = WATCHES.lock();
            if let Some(watch) = watches.iter_mut().find(|w| w.connection == connection)
                && !std::mem::replace(&mut watch.reported, true)
            {
                eprintln!(
                    "warning: the queue worker on `[db.{connection}]` could not count its queues \
                     for the debug viewer: {err}"
                );
            }
        }
    }
}

/// Every queue's counts at `now`, with its newest dead-letter jobs, or `None` when the counts are
/// `before`'s. Each queue is listed once, by name.
fn read(
    conn: &mut Wire,
    now: i64,
    before: Option<&[QueueState]>,
) -> io::Result<Option<Vec<QueueState>>> {
    conn.bound_next_exchange();
    let rows = cells(conn, Statement::Counts, &Bound::Int(now))?;
    // These servers have a queue's name as `nvs_stdlib::queue::stored_name` writes it.
    let stored = matches!(conn.dialect(), Dialect::Framed(_) | Dialect::SqlServer(_));
    // Each queue beside its name as the table has it, which the second statement sends.
    let mut listed: Vec<(String, QueueState)> = Vec::new();
    for row in rows {
        let [Cell::Text(name), pending, due, failed, dead] = row.as_slice() else {
            continue;
        };
        let at = match listed.iter().position(|(held, _)| held == name) {
            Some(at) => at,
            None => {
                let state = QueueState {
                    name: if stored {
                        nvs_stdlib::queue::shown_name(name)
                    } else {
                        name.clone()
                    },
                    pending: 0,
                    due: 0,
                    failed: 0,
                    dead: 0,
                    dead_jobs: Vec::new(),
                };
                listed.push((name.clone(), state));
                listed.len() - 1
            }
        };
        let queue = &mut listed[at].1;
        queue.pending += pending.count();
        queue.due += due.count();
        queue.failed += failed.count();
        queue.dead += dead.count();
    }
    listed.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name));
    let (names, mut queues): (Vec<String>, Vec<QueueState>) = listed.into_iter().unzip();
    if before == Some(queues.as_slice()) {
        return Ok(None);
    }
    for (name, queue) in names.into_iter().zip(&mut queues) {
        if queue.dead == 0 {
            continue;
        }
        conn.bound_next_exchange();
        for row in cells(conn, Statement::Dead, &Bound::Text(name))? {
            let [Cell::Int(id), Cell::Text(job), failed_at, attempts, errors] = row.as_slice()
            else {
                continue;
            };
            let error = match errors {
                Cell::Text(errors) => nvs_stdlib::queue::last_error(errors),
                _ => String::new(),
            };
            queue.dead_jobs.push(DeadJob {
                id: *id,
                job: job.clone(),
                at_us: failed_at.count().saturating_mul(1_000),
                attempts: attempts.count(),
                error: spool::first_line(&error),
            });
        }
    }
    Ok(Some(queues))
}

/// The two statements the snapshot sends.
#[derive(Clone, Copy)]
enum Statement {
    /// [`nvs_stdlib::queue::SNAPSHOT_POSTGRES`] and its dialects.
    Counts,
    /// [`nvs_stdlib::queue::SNAPSHOT_DEAD_POSTGRES`] and its dialects.
    Dead,
}

/// The one value each statement binds: the instant now, or the queue's name.
enum Bound {
    Int(i64),
    Text(String),
}

impl Bound {
    /// The octets a wire driver sends.
    fn octets(&self) -> Vec<u8> {
        match self {
            Bound::Int(at) => millis(*at),
            Bound::Text(name) => name.clone().into_bytes(),
        }
    }
}

/// One cell of an answer, narrowed to what the snapshot reads.
#[derive(Debug, PartialEq, Eq)]
enum Cell {
    Int(i64),
    Text(String),
    Other,
}

impl Cell {
    /// A count, which is never negative: anything else is `0`.
    fn count(&self) -> u64 {
        match self {
            Cell::Int(n) => u64::try_from(*n).unwrap_or(0),
            _ => 0,
        }
    }
}

/// Every row `statement` answers on `conn`, each cell narrowed to a [`Cell`].
fn cells(conn: &mut Wire, statement: Statement, bound: &Bound) -> io::Result<Vec<Vec<Cell>>> {
    use nvs_stdlib::queue as q;
    let mut all = Vec::new();
    match conn.dialect() {
        Dialect::Postgres(postgres) => {
            let sql = match statement {
                Statement::Counts => q::SNAPSHOT_POSTGRES,
                Statement::Dead => q::SNAPSHOT_DEAD_POSTGRES,
            };
            let sending = [bound.octets()];
            let mut answered = postgres.query(sql, &borrowed(&sending))?;
            let columns: Vec<nvs_db::PgColumn> = answered.columns().to_vec();
            while let Some(row) = answered.next_row()? {
                let mut cells = Vec::with_capacity(columns.len());
                for (at, column) in columns.iter().enumerate() {
                    cells.push(match column.scalar(row.column(at)?)? {
                        nvs_db::PgScalar::Int(n) => Cell::Int(n),
                        nvs_db::PgScalar::UInt(n) => {
                            i64::try_from(n).map_or(Cell::Other, Cell::Int)
                        }
                        nvs_db::PgScalar::Text(text) => Cell::Text(text.into_owned()),
                        _ => Cell::Other,
                    });
                }
                all.push(cells);
            }
        }
        Dialect::Framed(mut framed) => {
            let sql = match statement {
                Statement::Counts => q::SNAPSHOT_MYSQL,
                Statement::Dead => q::SNAPSHOT_DEAD_MYSQL,
            };
            let sending = [bound.octets()];
            framed_cells(&mut framed, sql, &borrowed(&sending), &mut all)?;
        }
        Dialect::SqlServer(tds) => {
            let sql = match statement {
                Statement::Counts => q::SNAPSHOT_SQLSERVER,
                Statement::Dead => q::SNAPSHOT_DEAD_SQLSERVER,
            };
            let sending = [bound.octets()];
            let mut answered = tds.query(sql, &borrowed(&sending))?;
            let columns: Vec<nvs_db::tds::TdsColumn> = answered.columns().to_vec();
            while let Some(row) = answered.next_row()? {
                let mut cells = Vec::with_capacity(columns.len());
                for (at, column) in columns.iter().enumerate() {
                    let Some(body) = row.column(at) else {
                        cells.push(Cell::Other);
                        continue;
                    };
                    cells.push(match nvs_db::tds::scalar(column, body)? {
                        nvs_db::tds::TdsScalar::Int(n) => Cell::Int(n),
                        nvs_db::tds::TdsScalar::Text(text) => Cell::Text(text.into_owned()),
                        _ => Cell::Other,
                    });
                }
                all.push(cells);
            }
        }
        Dialect::Sqlite(sqlite) => {
            let sql = match statement {
                Statement::Counts => q::SNAPSHOT_SQLITE,
                Statement::Dead => q::SNAPSHOT_DEAD_SQLITE,
            };
            let value = match bound {
                Bound::Int(at) => nvs_db::SqliteValue::Int(*at),
                Bound::Text(name) => nvs_db::SqliteValue::Text(name.clone()),
            };
            let mut answered = sqlite.query(sql, vec![value])?;
            while let Some(row) = answered.next_row() {
                all.push(
                    row.into_iter()
                        .map(|value| match value {
                            nvs_db::SqliteValue::Int(n) => Cell::Int(n),
                            nvs_db::SqliteValue::Text(text) => Cell::Text(text),
                            _ => Cell::Other,
                        })
                        .collect(),
                );
            }
        }
    }
    Ok(all)
}

/// [`cells`] over MySQL's framing, which MariaDB runs unchanged.
fn framed_cells(
    framed: &mut Framed<'_>,
    sql: &str,
    bound: &[Option<&[u8]>],
    all: &mut Vec<Vec<Cell>>,
) -> io::Result<()> {
    let mut answered = framed.query(sql, bound)?;
    let columns = answered.columns().to_vec();
    while let Some(row) = answered.next_row()? {
        let mut cells = Vec::with_capacity(columns.len());
        for (at, column) in columns.iter().enumerate() {
            let Some(body) = row.value(at) else {
                cells.push(Cell::Other);
                continue;
            };
            cells.push(match nvs_db::mysql::scalar(column, body)? {
                nvs_db::MySqlScalar::Int(n) => Cell::Int(n),
                nvs_db::MySqlScalar::UInt(n) => i64::try_from(n).map_or(Cell::Other, Cell::Int),
                nvs_db::MySqlScalar::Text(text) => Cell::Text(text.to_owned()),
                _ => Cell::Other,
            });
        }
        all.push(cells);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use nvs_db::SqliteValue as V;

    use super::super::Driven;
    use super::{Wire, read};

    /// Runs one statement on `conn` and drops its rows.
    fn ran(conn: &nvs_db::SqliteConn, sql: &str, params: Vec<V>) {
        let mut answered = conn
            .query(sql, params)
            .unwrap_or_else(|refused| panic!("`{sql}` runs: {refused}"));
        while answered.next_row().is_some() {}
    }

    /// A pending job on `queue`, due at `run_at`, that has run `attempts` times.
    fn job(conn: &nvs_db::SqliteConn, queue: &str, run_at: i64, attempts: i64) {
        ran(
            conn,
            "insert into nvs_jobs (queue, script, state, attempts, max_attempts, backoff_ms, \
             run_at, created_at) values (?, 'jobs/send.nvs', 0, ?, 3, 250, ?, 0)",
            vec![V::Text(queue.to_owned()), V::Int(attempts), V::Int(run_at)],
        );
    }

    /// A dead-letter job on `queue` with `id`, failed at `failed_at` milliseconds.
    fn dead(conn: &nvs_db::SqliteConn, queue: &str, id: i64, failed_at: i64) {
        let errors = nvs_stdlib::queue::dead_errors(
            None,
            failed_at,
            "RuntimeError",
            "the mail server did not answer\nat line 4",
        );
        ran(
            conn,
            "insert into nvs_dead_jobs (id, queue, script, attempts, max_attempts, backoff_ms, \
             run_at, created_at, failed_at, errors) values (?, ?, 'jobs/send.nvs', 3, 3, 250, 0, \
             0, ?, ?)",
            vec![
                V::Int(id),
                V::Text(queue.to_owned()),
                V::Int(failed_at),
                V::Text(errors),
            ],
        );
    }

    #[test]
    fn schedule_state_counts_each_queue_and_lists_its_newest_dead_jobs() {
        let dir = nvs_repo::scratch("worker-queue-snapshot");
        let block = nvs_config::tree::Database {
            driver: Some("sqlite".to_owned()),
            path: Some(dir.join("queue.db").display().to_string()),
            ..Default::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("the block resolves to a path");
        let conn = nvs_db::sqlite::open(&target).expect("the queue's file opens");
        for step in nvs_stdlib::queue::migration(nvs_db::Driver::Sqlite) {
            ran(&conn, &step.sql, Vec::new());
        }
        let now = 1_000_000;
        job(&conn, "mail", now - 1, 0);
        job(&conn, "mail", now - 1, 2);
        job(&conn, "mail", now + 60_000, 0);
        job(&conn, "reports", now + 60_000, 1);
        for id in 1..=25 {
            dead(&conn, "mail", id, now - 100_000 + id);
        }
        dead(&conn, "old", 99, now - 5);

        let mut wire = Wire {
            driver: Driven::Sqlite(conn),
            trust: 0, // A file is not judged by it.
        };
        let queues = read(&mut wire, now, None)
            .expect("the snapshot reads")
            .expect("a first read is always written");
        let names: Vec<&str> = queues.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(names, ["mail", "old", "reports"]);

        let mail = &queues[0];
        assert_eq!(
            (mail.pending, mail.due, mail.failed, mail.dead),
            (3, 2, 1, 25)
        );
        assert_eq!(mail.dead_jobs.len(), nvs_runtime::spool::QUEUE_DEAD_MAX);
        assert_eq!(mail.dead_jobs[0].id, 25, "the newest dead job is first");
        assert_eq!(mail.dead_jobs[0].at_us, 900_025_000);
        assert_eq!(mail.dead_jobs[0].attempts, 3);
        assert_eq!(
            mail.dead_jobs[0].error,
            "RuntimeError: the mail server did not answer\u{FFFD}at line 4",
            "a stored message has no line break, so the whole of it is the first line"
        );
        let old = &queues[1];
        assert_eq!((old.pending, old.dead, old.dead_jobs.len()), (0, 1, 1));
        let reports = &queues[2];
        assert_eq!(
            (reports.pending, reports.due, reports.failed, reports.dead),
            (1, 0, 1, 0)
        );
        assert!(reports.dead_jobs.is_empty());

        let counts: Vec<_> = queues
            .iter()
            .map(|q| nvs_runtime::spool::QueueState {
                dead_jobs: Vec::new(),
                ..q.clone()
            })
            .collect();
        assert_eq!(
            read(&mut wire, now, Some(&counts)).expect("the snapshot reads"),
            None,
            "the same counts write nothing"
        );
        drop(wire);
        drop(dir);
    }
}
