//! `GET /api/faults`: the `fault` events, newest first, each with its cause, its message and the
//! request or run it happened in (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! A fault is a request or a run stopped by a panic or a limit, or a TLS connection that failed
//! (`nvs_runtime::spool::FaultCause`). Its cause and message ride the event's outcome JSON, so a
//! page is one read of the partial `events_fault` index, which has only `fault` events.
//! `cause=<cause>` keeps one cause, and `before=<id>` is the page older than a fault the viewer
//! has. `limit` is the page size, at most [`PAGE_MAX`].
//!
//! A fault's event names its trace, so its request is the `requests` row of that trace that
//! started nearest the fault, and its run the `runs` row of it, each one indexed read. The page
//! names the watermark it was read at, so the viewer reads the newest page again at each new one.
//!
//! **What it spends:** one page of at most [`PAGE_MAX`] faults while it is written out, and two
//! indexed reads per fault on the page. Faults are rare, so a `cause` filter reads the fault index
//! alone.

use hyper::StatusCode;
use nvs_runtime::spool::FaultCause;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::api::{Api, answer, error, number};

/// The most faults one page lists.
const PAGE_MAX: i64 = 200;

/// The faults one page lists when `limit` is not given.
const PAGE_DEFAULT: i64 = 50;

/// Every cause a `cause=` filter takes.
const CAUSES: [FaultCause; 6] = [
    FaultCause::Panic,
    FaultCause::MemoryLimit,
    FaultCause::CpuTime,
    FaultCause::Timeout,
    FaultCause::OutputLimit,
    FaultCause::Tls,
];

/// `GET /api/faults`.
#[derive(Serialize)]
struct Faults {
    /// The newest batch the index had when the page was read.
    watermark: i64,
    faults: Vec<Fault>,
    /// The `before` that gives the next older page, or `None` when this page has the oldest.
    older: Option<i64>,
}

/// One fault.
#[derive(Serialize)]
struct Fault {
    id: i64,
    at_us: i64,
    /// What stopped the request or the run, or `tls`, such as `memory_limit`.
    cause: Option<String>,
    message: Option<String>,
    /// The request the fault happened in, or `None` when it happened in a run.
    request: Option<Request>,
    /// The run the fault happened in, or `None` when it happened in a request.
    run: Option<Run>,
}

/// The request a fault happened in.
#[derive(Serialize)]
struct Request {
    trace: String,
    span: Option<String>,
    method: String,
    path: String,
    status: i64,
}

/// The run a fault happened in.
#[derive(Serialize)]
struct Run {
    trace: String,
    /// What ran: `schedule`, `queue` or `command`.
    of: String,
    name: String,
}

/// A parsed query.
#[derive(Debug, Default, PartialEq, Eq)]
struct Query {
    cause: Option<&'static str>,
    before: Option<i64>,
    limit: Option<i64>,
}

impl Query {
    /// Reads `cause`, `before` and `limit`. Any other key is an error.
    fn parse(text: &str) -> Result<Self, String> {
        let mut query = Self::default();
        for pair in text.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "cause" => {
                    let cause = CAUSES
                        .iter()
                        .map(|cause| cause.as_str())
                        .find(|name| *name == value)
                        .ok_or_else(|| {
                            let names: Vec<&str> =
                                CAUSES.iter().map(|cause| cause.as_str()).collect();
                            format!("`cause` must be one of {}.", names.join(", "))
                        })?;
                    query.cause = Some(cause);
                }
                "before" => query.before = Some(number(key, value)?),
                "limit" => {
                    let limit = number(key, value)?;
                    if !(1..=PAGE_MAX).contains(&limit) {
                        return Err(format!("`limit` must be from 1 to {PAGE_MAX}."));
                    }
                    query.limit = Some(limit);
                }
                _ => return Err(format!("`{key}` is not a filter of the faults.")),
            }
        }
        Ok(query)
    }
}

/// `GET /api/faults` with `query`: the status and the JSON body.
pub(crate) fn faults(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    let query = match Query::parse(query.unwrap_or_default()) {
        Ok(query) => query,
        Err(message) => return error(StatusCode::BAD_REQUEST, &message),
    };
    let limit = query.limit.unwrap_or(PAGE_DEFAULT);
    answer(api.read(|db| {
        let tx = db.transaction()?;
        let watermark = super::api::watermark(&tx)?;
        let rows = {
            let mut statement = tx.prepare_cached(
                "SELECT id, at_us, trace, json_extract(outcome, '$.cause'), \
                 json_extract(outcome, '$.message') FROM events \
                 WHERE kind = 'fault' AND id < ?1 \
                 AND (?2 IS NULL OR json_extract(outcome, '$.cause') = ?2) \
                 ORDER BY id DESC LIMIT ?3",
            )?;
            statement
                .query_map(
                    params![query.before.unwrap_or(i64::MAX), query.cause, limit + 1],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<String>>(3)?,
                            row.get::<_, Option<String>>(4)?,
                        ))
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let more = rows.len() > usize::try_from(limit).unwrap_or(usize::MAX);
        let mut faults = Vec::with_capacity(rows.len());
        {
            let mut request = tx.prepare_cached(
                "SELECT span, method, path, status FROM requests WHERE trace = ?1 \
                 ORDER BY abs(start_us - ?2) LIMIT 1",
            )?;
            let mut run = tx.prepare_cached(
                "SELECT of, name FROM runs WHERE trace = ?1 ORDER BY abs(start_us - ?2) LIMIT 1",
            )?;
            for (id, at_us, trace, cause, message) in rows
                .into_iter()
                .take(usize::try_from(limit).unwrap_or(usize::MAX))
            {
                let found = request
                    .query_row(params![trace, at_us], |row| {
                        Ok(Request {
                            trace: trace.clone(),
                            span: row.get(0)?,
                            method: row.get(1)?,
                            path: row.get(2)?,
                            status: row.get(3)?,
                        })
                    })
                    .optional()?;
                let ran = if found.is_some() {
                    None
                } else {
                    run.query_row(params![trace, at_us], |row| {
                        Ok(Run {
                            trace: trace.clone(),
                            of: row.get(0)?,
                            name: row.get(1)?,
                        })
                    })
                    .optional()?
                };
                faults.push(Fault {
                    id,
                    at_us,
                    cause,
                    message,
                    request: found,
                    run: ran,
                });
            }
        }
        tx.commit()?;
        let older = if more {
            faults.last().map(|fault| fault.id)
        } else {
            None
        };
        Ok(Faults {
            watermark,
            faults,
            older,
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::Query;

    #[test]
    fn a_fault_query_takes_a_cause_a_cursor_and_a_limit() {
        assert_eq!(
            Query::parse("cause=memory_limit&before=12&limit=5"),
            Ok(Query {
                cause: Some("memory_limit"),
                before: Some(12),
                limit: Some(5),
            })
        );
        assert!(Query::parse("cause=oom").is_err());
        assert!(Query::parse("limit=0").is_err());
        assert!(Query::parse("route=/").is_err());
    }
}
