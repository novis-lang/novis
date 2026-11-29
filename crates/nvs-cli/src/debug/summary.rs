//! The viewer's figures over many requests: the summary tiles, the Routes view, the Queries view and
//! the health of the recording
//! (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! **Each answer is a bounded read, and none changes a record.**
//!
//! - `GET /api/summary` counts the requests and the errors in twelve buckets over the five minutes
//!   before `until` (now by default), with the p50, p95 and longest duration. It reads at most the
//!   newest [`SUMMARY_ROWS`] requests of the window on `requests_start`, and `cut` says when it
//!   stopped there.
//! - `GET /api/routes` gives each method and route of the newest [`ROUTE_ROWS`] requests its
//!   count, its errors, its mean query count, its longest duration, when it was last seen, and its
//!   p50 and p95, at most [`ROUTES_MAX`] routes by count, and `partial` says when older requests
//!   were not counted. The percentiles read each route's newest [`ROUTE_DURATIONS`] durations on
//!   the `requests_route` index, and `durations` says how many.
//! - `GET /api/statements` gives each query call site in the newest [`STATEMENT_SCAN`] event ids
//!   its file, line and file hash, the newest statement text, how often it ran, its total and
//!   longest time, how many requests reached it, and in how many of them one statement text ran
//!   there more than once, at most [`STATEMENTS_MAX`] sites by total time, and `partial` says when
//!   older events were not read. A repeat is the one
//!   `rule:ide/a-query-lens-shows-what-one-recorded-request-ran-at-a-site` defines, so the editor's
//!   lens and the viewer agree. An edit of the file gives it a new hash, and so a new site.
//! - `GET /api/outbound` gives each kind and peer of the newest [`OUTBOUND_SCAN`] outbound events
//!   (`http`, `mail`, `cache` and `queue`, and any kind whose event names a peer) its count, how
//!   many of those threw, its total and longest time, when it was last called, how many requests
//!   and runs called it, and the class of the newest error it threw, at most [`OUTBOUND_MAX`]
//!   peers by total time. It reads the partial `events_peer` index, so it reads no other event,
//!   and `partial` says when older outbound events were not read.
//! - `GET /api/copies` gives each copy site and reason of the newest [`COPY_SCAN`] copy rows its
//!   file, line and file hash, the reason's help, how many times it copied, the entries or bytes
//!   those copies copied, how many requests and runs reached it, and when it last copied, at most
//!   [`COPY_SITES_MAX`] sites with the most copies first. `partial` says when older copy rows
//!   were not read.
//! - `GET /api/coverage/summary` sums each file's per-line counts over the newest
//!   [`COVERAGE_SCAN`] coverage records, at most [`COVERAGE_FILES`] files, the files of the
//!   newest records first. For each file it names `sources`, the newest record that names it, so
//!   the viewer reads the file's text with `GET /api/source?coverage=<id>`, whose check is
//!   unchanged: the page never names a path of its own choosing. `elided` counts the records too
//!   long to keep, and `partial` says when older records were not read.
//! - `GET /api/health` counts the `dropped`, `unparseable` and `quarantine` rows, the records the
//!   dropped rows lost, and says whether a replay target is known.
//!
//! An error is a request with a status of 500 or more, or one that threw. A percentile is the
//! nearest rank of the sorted durations, computed here, because SQLite has none.
//!
//! **What it spends:** each answer reads a fixed number of rows at most, whatever the size of the
//! index, on the one read connection: [`SUMMARY_ROWS`] requests, [`ROUTE_ROWS`] requests and
//! [`ROUTE_DURATIONS`] per listed route, [`STATEMENT_SCAN`] event ids, [`OUTBOUND_SCAN`]
//! outbound events, [`COPY_SCAN`] copy rows, or [`COVERAGE_SCAN`] coverage records. The summed
//! coverage parses one record's text at a time and holds one count per line of at most
//! [`COVERAGE_FILES`] files. One answer holds at most
//! [`SUMMARY_ROWS`] durations, or [`ROUTE_DURATIONS`] for one route at a time, while it is computed,
//! and SQLite's group table for at most the routes or sites those rows name.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use hyper::StatusCode;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::api::{Api, answer, error, number};

/// The time the summary covers, in microseconds.
const WINDOW_US: i64 = 300_000_000;

/// How many buckets the summary splits its window into.
const BUCKETS: i64 = 12;

/// The most requests the summary reads.
const SUMMARY_ROWS: i64 = 10_000;

/// The most routes `GET /api/routes` lists.
const ROUTES_MAX: i64 = 200;

/// How many of the newest requests `GET /api/routes` counts.
const ROUTE_ROWS: i64 = 10_000;

/// How many of a route's newest durations its percentiles read.
const ROUTE_DURATIONS: i64 = 500;

/// The most call sites `GET /api/statements` lists.
const STATEMENTS_MAX: i64 = 200;

/// How many of the newest event ids `GET /api/statements` reads.
const STATEMENT_SCAN: i64 = 100_000;

/// The most kinds and peers `GET /api/outbound` lists.
const OUTBOUND_MAX: i64 = 200;

/// How many of the newest outbound events `GET /api/outbound` reads.
const OUTBOUND_SCAN: i64 = 20_000;

/// The most copy sites `GET /api/copies` lists.
const COPY_SITES_MAX: i64 = 200;

/// The newest copy rows `GET /api/copies` reads.
const COPY_SCAN: i64 = 20_000;

/// The newest coverage records `GET /api/coverage/summary` sums.
const COVERAGE_SCAN: i64 = 200;

/// The most files `GET /api/coverage/summary` sums.
const COVERAGE_FILES: usize = 500;

/// `GET /api/summary`.
#[derive(Debug, Serialize)]
struct Summary {
    /// The end of the window, in microseconds since the epoch.
    until_us: i64,
    window_us: i64,
    bucket_us: i64,
    /// The buckets, oldest first.
    buckets: Vec<Bucket>,
    count: i64,
    errors: i64,
    p50_us: Option<i64>,
    p95_us: Option<i64>,
    max_us: Option<i64>,
    /// Whether the window had more than [`SUMMARY_ROWS`] requests, so only the newest are counted.
    cut: bool,
}

/// One bucket of the summary.
#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Bucket {
    count: i64,
    errors: i64,
}

/// `GET /api/routes`.
#[derive(Serialize)]
struct Routes {
    routes: Vec<Route>,
    /// Whether the requests read had more routes than [`ROUTES_MAX`].
    cut: bool,
    /// Whether the index has requests older than the newest [`ROUTE_ROWS`], which are not counted.
    partial: bool,
}

/// One method and route.
#[derive(Serialize)]
struct Route {
    method: String,
    /// The route pattern, or `None` for the requests no route matched.
    route: Option<String>,
    count: i64,
    errors: i64,
    mean_queries: f64,
    max_us: i64,
    /// When its newest request started.
    last_us: i64,
    p50_us: i64,
    p95_us: i64,
    /// How many durations the percentiles stand on, at most [`ROUTE_DURATIONS`].
    durations: i64,
}

/// `GET /api/statements`.
#[derive(Serialize)]
struct Statements {
    statements: Vec<Statement>,
    /// Whether the events read had more sites than [`STATEMENTS_MAX`].
    cut: bool,
    /// Whether the index has events older than the newest [`STATEMENT_SCAN`] ids, which are not
    /// counted.
    partial: bool,
}

/// One query call site.
#[derive(Serialize)]
struct Statement {
    file: String,
    line: i64,
    /// The BLAKE3 of the file's text when the program was compiled.
    hash: String,
    /// The newest statement text that ran there.
    sql: String,
    count: i64,
    total_us: i64,
    max_us: i64,
    /// How many requests ran a statement there.
    requests: i64,
    /// In how many of them one statement text ran there more than once.
    repeated: i64,
}

/// `GET /api/outbound`.
#[derive(Serialize)]
struct Outbound {
    peers: Vec<Peer>,
    /// Whether the events read had more kinds and peers than [`OUTBOUND_MAX`].
    cut: bool,
    /// Whether the index has outbound events older than the newest [`OUTBOUND_SCAN`], which are
    /// not counted.
    partial: bool,
}

/// One kind of outbound call to one peer.
#[derive(Serialize)]
struct Peer {
    /// The event kind, such as `http`.
    kind: String,
    /// What the calls reached: a host and port, a mail block, a cache store or a queue.
    peer: String,
    count: i64,
    /// How many of the calls threw.
    failed: i64,
    total_us: i64,
    max_us: i64,
    /// When its newest call started.
    last_us: i64,
    /// How many requests and runs made a call to it.
    requests: i64,
    /// The class of the newest error a call to it threw, or `None` where none threw.
    error: Option<String>,
}

/// `GET /api/copies`.
#[derive(Serialize)]
struct Copies {
    sites: Vec<CopySite>,
    /// Whether the rows read had more sites than [`COPY_SITES_MAX`].
    cut: bool,
    /// Whether the index has copy rows older than the newest [`COPY_SCAN`], which are not counted.
    partial: bool,
}

/// One copy site and reason over many requests.
#[derive(Serialize)]
struct CopySite {
    file: String,
    line: i64,
    /// The BLAKE3 of the file's text when the program was compiled.
    hash: String,
    /// The reason's snake-case name.
    reason: String,
    /// The reason's help, or `None` for a reason this build does not know.
    help: Option<&'static str>,
    /// How many times the site copied.
    copies: i64,
    /// The entries or bytes those copies copied.
    units: i64,
    /// How many requests and runs copied there.
    requests: i64,
    /// When its newest copy row was written.
    last_us: i64,
}

/// `GET /api/coverage/summary`.
#[derive(Serialize)]
struct CoverageSummary {
    /// File path to line number to the times it ran, summed. A line that did not run is absent.
    files: BTreeMap<String, BTreeMap<u32, i64>>,
    /// File path to the id of the newest coverage record that names it.
    sources: BTreeMap<String, i64>,
    /// How many coverage records were read.
    records: i64,
    /// How many of them were too long to keep, so they list no line.
    elided: i64,
    /// Whether the records named more files than [`COVERAGE_FILES`].
    cut: bool,
    /// Whether the index has coverage records older than the newest [`COVERAGE_SCAN`].
    partial: bool,
}

impl CoverageSummary {
    /// A sum of no record.
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            sources: BTreeMap::new(),
            records: 0,
            elided: 0,
            cut: false,
            partial: false,
        }
    }

    /// Adds the per-line counts of the coverage record `id`, whose files are the JSON text
    /// `files`. A record added later is older, so a file's source is the first record that names
    /// it. A file past [`COVERAGE_FILES`] is not added, and sets `cut`. A text that is not a map
    /// of files to maps of lines to counts adds nothing.
    fn add(&mut self, id: i64, files: &str) {
        let Ok(files) =
            serde_json::from_str::<BTreeMap<String, BTreeMap<String, serde_json::Value>>>(files)
        else {
            return;
        };
        for (file, lines) in files {
            if !self.files.contains_key(&file) {
                if self.files.len() >= COVERAGE_FILES {
                    self.cut = true;
                    continue;
                }
                self.sources.insert(file.clone(), id);
            }
            let counts = self.files.entry(file).or_default();
            for (line, count) in lines {
                if let (Ok(line), Some(count)) = (line.parse::<u32>(), count.as_i64()) {
                    let total = counts.entry(line).or_insert(0);
                    *total = total.saturating_add(count);
                }
            }
        }
    }
}

/// `GET /api/health`.
#[derive(Serialize)]
struct Health {
    /// How many times a writer recorded that it dropped records.
    dropped: i64,
    /// How many records those drops lost.
    dropped_records: i64,
    unparseable: i64,
    quarantine: i64,
    /// Whether this service knows a server to replay a request to.
    replay: bool,
}

/// `GET /api/summary` with `query`, which may name `until`.
pub(crate) fn summary(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut until = None;
    for pair in query
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
    {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "until" => match number(key, value) {
                Ok(value) => until = Some(value),
                Err(message) => return error(StatusCode::BAD_REQUEST, &message),
            },
            _ => {
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{key}` is not a key of the summary."),
                );
            }
        }
    }
    let until = until.unwrap_or_else(now_us);
    answer(api.read(|db| {
        let mut statement = db.prepare_cached(
            "SELECT start_us, duration_us, status >= 500 OR exception_group IS NOT NULL \
             FROM requests WHERE start_us >= ?1 AND start_us < ?2 \
             ORDER BY start_us DESC LIMIT ?3",
        )?;
        let rows = statement
            .query_map(params![until - WINDOW_US, until, SUMMARY_ROWS + 1], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<(i64, i64, bool)>>>()?;
        Ok(summarise(until, rows))
    }))
}

/// The summary of `rows`, each a start, a duration and whether it failed, newest first, of the
/// window that ends at `until`.
fn summarise(until: i64, mut rows: Vec<(i64, i64, bool)>) -> Summary {
    let cut = rows.len() > usize::try_from(SUMMARY_ROWS).unwrap_or(usize::MAX);
    rows.truncate(usize::try_from(SUMMARY_ROWS).unwrap_or(usize::MAX));
    let bucket_us = WINDOW_US / BUCKETS;
    let from = until - WINDOW_US;
    let mut buckets = vec![Bucket::default(); usize::try_from(BUCKETS).unwrap_or(0)];
    let mut durations = Vec::with_capacity(rows.len());
    let mut errors = 0;
    for (start, duration, failed) in rows {
        let at = usize::try_from((start - from) / bucket_us)
            .unwrap_or(0)
            .min(buckets.len() - 1);
        buckets[at].count += 1;
        if failed {
            buckets[at].errors += 1;
            errors += 1;
        }
        durations.push(duration);
    }
    durations.sort_unstable();
    Summary {
        until_us: until,
        window_us: WINDOW_US,
        bucket_us,
        buckets,
        count: i64::try_from(durations.len()).unwrap_or(i64::MAX),
        errors,
        p50_us: percentile(&durations, 50),
        p95_us: percentile(&durations, 95),
        max_us: durations.last().copied(),
        cut,
    }
}

/// `GET /api/routes`, which takes no key.
pub(crate) fn routes(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the routes") {
        return message;
    }
    answer(api.read(|db| {
        let tx = db.transaction()?;
        let mut routes = {
            let mut statement = tx.prepare_cached(
                "SELECT method, route, count(*), \
                 sum(status >= 500 OR exception_group IS NOT NULL), avg(queries), \
                 max(duration_us), max(start_us) \
                 FROM (SELECT method, route, status, exception_group, queries, duration_us, \
                       start_us FROM requests ORDER BY id DESC LIMIT ?1) \
                 GROUP BY method, route \
                 ORDER BY count(*) DESC, method, route LIMIT ?2",
            )?;
            statement
                .query_map([ROUTE_ROWS, ROUTES_MAX + 1], |row| {
                    Ok(Route {
                        method: row.get(0)?,
                        route: row.get(1)?,
                        count: row.get(2)?,
                        errors: row.get(3)?,
                        mean_queries: row.get(4)?,
                        max_us: row.get(5)?,
                        last_us: row.get(6)?,
                        p50_us: 0,
                        p95_us: 0,
                        durations: 0,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let cut = routes.len() > usize::try_from(ROUTES_MAX).unwrap_or(usize::MAX);
        routes.truncate(usize::try_from(ROUTES_MAX).unwrap_or(usize::MAX));
        {
            let mut statement = tx.prepare_cached(
                "SELECT duration_us FROM requests WHERE method = ?1 AND route IS ?2 \
                 ORDER BY start_us DESC LIMIT ?3",
            )?;
            for route in &mut routes {
                let mut durations = statement
                    .query_map(params![route.method, route.route, ROUTE_DURATIONS], |row| {
                        row.get(0)
                    })?
                    .collect::<rusqlite::Result<Vec<i64>>>()?;
                durations.sort_unstable();
                route.p50_us = percentile(&durations, 50).unwrap_or(0);
                route.p95_us = percentile(&durations, 95).unwrap_or(0);
                route.durations = i64::try_from(durations.len()).unwrap_or(i64::MAX);
            }
        }
        let requests: i64 = tx.query_row(
            "SELECT count(*) FROM (SELECT 1 FROM requests ORDER BY id DESC LIMIT ?1)",
            [ROUTE_ROWS + 1],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Routes {
            routes,
            cut,
            partial: requests > ROUTE_ROWS,
        })
    }))
}

/// `GET /api/statements`, which takes no key.
pub(crate) fn statements(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the statements") {
        return message;
    }
    answer(api.read(|db| {
        let tx = db.transaction()?;
        let (newest, oldest): (Option<i64>, Option<i64>) =
            tx.query_row("SELECT max(id), min(id) FROM events", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        let floor = newest.unwrap_or(0) - STATEMENT_SCAN;
        let sites = {
            let mut statement = tx.prepare_cached(
                "SELECT hash, line, sum(n), sum(spent), max(slowest), count(DISTINCT trace), \
                 count(DISTINCT CASE WHEN n > 1 THEN trace END), max(newest) \
                 FROM (SELECT site_hash AS hash, site_line AS line, trace, count(*) AS n, \
                       sum(max(end_us - start_us, 0)) AS spent, \
                       max(max(end_us - start_us, 0)) AS slowest, max(id) AS newest \
                       FROM events WHERE id > ?1 AND kind = 'query' AND site_hash IS NOT NULL \
                       AND site_line IS NOT NULL \
                       GROUP BY site_hash, site_line, trace, sql) \
                 GROUP BY hash, line ORDER BY sum(spent) DESC, hash, line LIMIT ?2",
            )?;
            statement
                .query_map([floor, STATEMENTS_MAX + 1], |row| {
                    Ok((
                        Statement {
                            file: String::new(),
                            line: row.get(1)?,
                            hash: row.get(0)?,
                            sql: String::new(),
                            count: row.get(2)?,
                            total_us: row.get(3)?,
                            max_us: row.get(4)?,
                            requests: row.get(5)?,
                            repeated: row.get(6)?,
                        },
                        row.get::<_, i64>(7)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let cut = sites.len() > usize::try_from(STATEMENTS_MAX).unwrap_or(usize::MAX);
        let mut statements = Vec::with_capacity(sites.len());
        {
            let mut text = tx.prepare_cached("SELECT site_file, sql FROM events WHERE id = ?1")?;
            for (mut site, id) in sites
                .into_iter()
                .take(usize::try_from(STATEMENTS_MAX).unwrap_or(usize::MAX))
            {
                let found: Option<(Option<String>, Option<String>)> = text
                    .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?;
                let (file, sql) = found.unwrap_or_default();
                site.file = file.unwrap_or_default();
                site.sql = sql.unwrap_or_default();
                statements.push(site);
            }
        }
        tx.commit()?;
        Ok(Statements {
            statements,
            cut,
            partial: oldest.is_some_and(|oldest| oldest <= floor),
        })
    }))
}

/// `GET /api/outbound`, which takes no key.
pub(crate) fn outbound(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the outbound calls") {
        return message;
    }
    answer(api.read(|db| {
        let tx = db.transaction()?;
        let groups = {
            let mut statement = tx.prepare_cached(
                "SELECT kind, peer, count(*), count(error), sum(max(end_us - start_us, 0)), \
                 max(max(end_us - start_us, 0)), max(start_us), count(DISTINCT trace), \
                 max(CASE WHEN error IS NOT NULL THEN id END) \
                 FROM (SELECT id, kind, peer, error, start_us, end_us, trace FROM events \
                       WHERE peer IS NOT NULL ORDER BY id DESC LIMIT ?1) \
                 GROUP BY kind, peer \
                 ORDER BY sum(max(end_us - start_us, 0)) DESC, kind, peer LIMIT ?2",
            )?;
            statement
                .query_map([OUTBOUND_SCAN, OUTBOUND_MAX + 1], |row| {
                    Ok((
                        Peer {
                            kind: row.get(0)?,
                            peer: row.get(1)?,
                            count: row.get(2)?,
                            failed: row.get(3)?,
                            total_us: row.get(4)?,
                            max_us: row.get(5)?,
                            last_us: row.get(6)?,
                            requests: row.get(7)?,
                            error: None,
                        },
                        row.get::<_, Option<i64>>(8)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let cut = groups.len() > usize::try_from(OUTBOUND_MAX).unwrap_or(usize::MAX);
        let mut peers = Vec::with_capacity(groups.len());
        {
            let mut newest = tx.prepare_cached("SELECT error FROM events WHERE id = ?1")?;
            for (mut peer, failed) in groups
                .into_iter()
                .take(usize::try_from(OUTBOUND_MAX).unwrap_or(usize::MAX))
            {
                if let Some(id) = failed {
                    peer.error = newest
                        .query_row([id], |row| row.get(0))
                        .optional()?
                        .flatten();
                }
                peers.push(peer);
            }
        }
        let read: i64 = tx.query_row(
            "SELECT count(*) FROM (SELECT 1 FROM events WHERE peer IS NOT NULL \
             ORDER BY id DESC LIMIT ?1)",
            [OUTBOUND_SCAN + 1],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Outbound {
            peers,
            cut,
            partial: read > OUTBOUND_SCAN,
        })
    }))
}

/// `GET /api/copies`, which takes no key.
pub(crate) fn copies(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the copies") {
        return message;
    }
    answer(api.read(|db| {
        let tx = db.transaction()?;
        let groups = {
            let mut statement = tx.prepare_cached(
                "SELECT hash, line, reason, sum(copies), sum(units), count(DISTINCT trace), \
                 max(at_us), max(id) \
                 FROM (SELECT id, hash, line, reason, copies, units, trace, at_us FROM copies \
                       ORDER BY id DESC LIMIT ?1) \
                 GROUP BY hash, line, reason \
                 ORDER BY sum(copies) DESC, sum(units) DESC, hash, line, reason LIMIT ?2",
            )?;
            statement
                .query_map([COPY_SCAN, COPY_SITES_MAX + 1], |row| {
                    let reason: String = row.get(2)?;
                    Ok((
                        CopySite {
                            file: String::new(),
                            line: row.get(1)?,
                            hash: row.get(0)?,
                            help: nvs_ir::copies::Reason::from_name(&reason)
                                .map(nvs_ir::copies::Reason::help),
                            reason,
                            copies: row.get(3)?,
                            units: row.get(4)?,
                            requests: row.get(5)?,
                            last_us: row.get(6)?,
                        },
                        row.get::<_, i64>(7)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let cut = groups.len() > usize::try_from(COPY_SITES_MAX).unwrap_or(usize::MAX);
        let mut sites = Vec::with_capacity(groups.len());
        {
            let mut file = tx.prepare_cached("SELECT file FROM copies WHERE id = ?1")?;
            for (mut site, id) in groups
                .into_iter()
                .take(usize::try_from(COPY_SITES_MAX).unwrap_or(usize::MAX))
            {
                site.file = file
                    .query_row([id], |row| row.get(0))
                    .optional()?
                    .unwrap_or_default();
                sites.push(site);
            }
        }
        let read: i64 = tx.query_row(
            "SELECT count(*) FROM (SELECT 1 FROM copies ORDER BY id DESC LIMIT ?1)",
            [COPY_SCAN + 1],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Copies {
            sites,
            cut,
            partial: read > COPY_SCAN,
        })
    }))
}

/// `GET /api/coverage/summary`, which takes no key.
pub(crate) fn coverage(api: &Api, query: Option<&str>) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the summed coverage") {
        return message;
    }
    answer(api.read(|db| {
        let mut summed = CoverageSummary::new();
        let mut statement =
            db.prepare_cached("SELECT id, files, elided FROM coverage ORDER BY id DESC LIMIT ?1")?;
        let mut rows = statement.query([COVERAGE_SCAN + 1])?;
        while let Some(row) = rows.next()? {
            if summed.records == COVERAGE_SCAN {
                summed.partial = true;
                break;
            }
            summed.records += 1;
            if row.get::<_, bool>(2)? {
                summed.elided += 1;
                continue;
            }
            summed.add(row.get(0)?, &row.get::<_, String>(1)?);
        }
        Ok(summed)
    }))
}

/// `GET /api/health`, which takes no key. `replay` says whether the service has a target.
pub(crate) fn health(api: &Api, query: Option<&str>, replay: bool) -> (StatusCode, Vec<u8>) {
    if let Some(message) = no_keys(query, "the health") {
        return message;
    }
    answer(api.read(|db| {
        db.query_row(
            "SELECT (SELECT count(*) FROM dropped), \
                    (SELECT coalesce(sum(records), 0) FROM dropped), \
                    (SELECT count(*) FROM unparseable), \
                    (SELECT count(*) FROM quarantine)",
            [],
            |row| {
                Ok(Health {
                    dropped: row.get(0)?,
                    dropped_records: row.get(1)?,
                    unparseable: row.get(2)?,
                    quarantine: row.get(3)?,
                    replay,
                })
            },
        )
    }))
}

/// A `400` when `query` names any key, which a route of `what` does not take.
fn no_keys(query: Option<&str>, what: &str) -> Option<(StatusCode, Vec<u8>)> {
    query
        .unwrap_or_default()
        .split('&')
        .find(|pair| !pair.is_empty())
        .map(|pair| {
            let key = pair.split_once('=').map_or(pair, |(key, _)| key);
            error(
                StatusCode::BAD_REQUEST,
                &format!("`{key}` is not a key of {what}."),
            )
        })
}

/// The nearest-rank `p`th percentile of `sorted`, or `None` when it is empty.
fn percentile(sorted: &[i64], p: usize) -> Option<i64> {
    let rank = (sorted.len() * p).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// Now, in microseconds since the epoch.
fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_micros()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, BUCKETS, CoverageSummary, WINDOW_US, percentile, summarise};

    #[test]
    fn summed_coverage_adds_each_line_and_names_the_newest_record_of_each_file() {
        let mut summed = CoverageSummary::new();
        summed.add(9, r#"{"app/a.nvs":{"3":2,"4":1}}"#);
        summed.add(5, r#"{"app/a.nvs":{"3":5},"app/b.nvs":{"1":1}}"#);
        summed.add(4, "not json");
        assert_eq!(summed.files["app/a.nvs"], BTreeMap::from([(3, 7), (4, 1)]));
        assert_eq!(summed.files["app/b.nvs"], BTreeMap::from([(1, 1)]));
        assert_eq!(summed.sources["app/a.nvs"], 9);
        assert_eq!(summed.sources["app/b.nvs"], 5);
        assert!(!summed.cut);
    }

    #[test]
    fn a_percentile_is_the_nearest_rank() {
        assert_eq!(percentile(&[], 50), None);
        assert_eq!(percentile(&[7], 95), Some(7));
        let hundred: Vec<i64> = (1..=100).collect();
        assert_eq!(percentile(&hundred, 50), Some(50));
        assert_eq!(percentile(&hundred, 95), Some(95));
        assert_eq!(percentile(&[1, 2, 3, 4], 50), Some(2));
    }

    #[test]
    fn the_summary_counts_each_request_in_its_bucket() {
        let until = 1_000 * WINDOW_US;
        let bucket = WINDOW_US / BUCKETS;
        let summary = summarise(
            until,
            vec![
                (until - 1, 30, true),
                (until - bucket - 1, 10, false),
                (until - WINDOW_US, 20, false),
            ],
        );
        let counts: Vec<i64> = summary.buckets.iter().map(|b| b.count).collect();
        assert_eq!(counts, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
        assert_eq!(summary.buckets[11].errors, 1);
        assert_eq!((summary.count, summary.errors), (3, 1));
        assert_eq!(
            (summary.p50_us, summary.p95_us, summary.max_us),
            (Some(20), Some(30), Some(30))
        );
        assert!(!summary.cut);
    }
}
