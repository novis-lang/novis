//! `GET /api/schedule` and `GET /api/queues`: the newest `schedule` and `queue` snapshots a
//! running server wrote, for the viewer's Schedule page
//! (`rule:testing/the-schedule-and-the-queues-are-snapshots`).
//!
//! **Each is one row.** The ingester keeps the newest line of each kind in `snapshots`, so an
//! answer is one indexed read and the record as the server wrote it. An index with no snapshot
//! yet gives `at_us: null` and empty lists, so the page draws "nothing recorded" and not an error.
//!
//! **What it spends:** one row read and one snapshot decoded per API request.

use hyper::StatusCode;
use nvs_runtime::spool::{QueueState, Record, ScheduleEntry};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::api;

/// The answer of `GET /api/schedule`.
#[derive(Serialize)]
struct Schedule {
    /// When the server wrote the snapshot, in Unix microseconds, or `None` before the first one.
    at_us: Option<i64>,
    /// Every `[[schedule]]` entry, in the configuration's order.
    entries: Vec<ScheduleEntry>,
}

/// The answer of `GET /api/queues`.
#[derive(Serialize)]
struct Queues {
    /// When the server wrote the snapshot, in Unix microseconds, or `None` before the first one.
    at_us: Option<i64>,
    /// The `[db.<name>]` block the queue tables are in, or `None` before the first snapshot.
    connection: Option<String>,
    /// Each queue's counts and its newest dead-letter jobs.
    queues: Vec<QueueState>,
}

/// The newest snapshot of `kind` and its time, or `None` when the index has none.
fn newest(db: &Connection, kind: &str) -> rusqlite::Result<Option<(i64, Record)>> {
    let row: Option<(i64, String)> = db
        .query_row(
            "SELECT at_us, body FROM snapshots WHERE kind = ?1",
            params![kind],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    // The ingester wrote the body from a record, so one that does not read back is a row an older
    // build wrote, and it is the same as no snapshot.
    Ok(row.and_then(|(at, body)| Some((at, serde_json::from_str(&body).ok()?))))
}

/// The status and JSON error for a query, where these endpoints read none.
fn no_query(query: Option<&str>) -> Option<(StatusCode, Vec<u8>)> {
    query
        .filter(|query| !query.is_empty())
        .map(|_| api::error(StatusCode::BAD_REQUEST, "This endpoint reads no query."))
}

/// `GET /api/schedule`: the status and the JSON body.
pub(crate) fn schedule(api: &api::Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(refused) = no_query(query) {
        return refused;
    }
    api::answer(api.read(|db| {
        Ok(match newest(db, "schedule")? {
            Some((at, Record::Schedule(snapshot))) => Schedule {
                at_us: Some(at),
                entries: snapshot.entries,
            },
            _ => Schedule {
                at_us: None,
                entries: Vec::new(),
            },
        })
    }))
}

/// `GET /api/queues`: the status and the JSON body.
pub(crate) fn queues(api: &api::Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(refused) = no_query(query) {
        return refused;
    }
    api::answer(api.read(|db| {
        Ok(match newest(db, "queue")? {
            Some((at, Record::Queue(snapshot))) => Queues {
                at_us: Some(at),
                connection: Some(snapshot.connection),
                queues: snapshot.queues,
            },
            _ => Queues {
                at_us: None,
                connection: None,
                queues: Vec::new(),
            },
        })
    }))
}
