//! `GET /api/debug`, `GET /api/debug/sites` and `GET /api/debug/count`: the records `Core\Debug`
//! calls left, across every request and run, which the viewer's Debug page lists and its rail
//! counts (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! **Three kinds, each with its call site.** A dump is a `dump` call, a profile a `startProfile`
//! call and a trace a `startTrace` call, in the `dumps`, `profiles` and `traces` tables. Each row
//! names the file and line of the call that made it ([`SOURCES`]). A profile or a trace an older
//! build wrote has no call site, and its `file` and `line` are `null`.
//!
//! **One page is the newest rows of each kind, merged.** `GET /api/debug` reads the three tables
//! the way [`super::stream`] reads its tables: each gives its newest rows past the cursor through
//! its time index, at most a page of them, and the page is the newest of those.
//! `before=<time>.<key>` is the page older than a record the viewer has, and `since=<batch>` is
//! what arrived after a watermark. A record's key is its id times eight plus its kind's code: 3
//! for a dump, as in the stream, 0 for a profile and 6 for a trace, so it is unique on the page.
//!
//! **The filters.** `kind` is a comma list of `dump`, `profile` and `trace`. `file` and `line`
//! name one call site together, read on each table's `_site` index. `route` keeps the records of
//! the requests with that route. `q` is words and phrases, read the way the search box reads them,
//! and matched on the `search` table's text of each dump, so its cost grows with the dumps that
//! match. A profile and a trace have no text, so `q` keeps dumps alone.
//!
//! **Every record names its owner.** A record's request is found as the stream finds it. A record
//! that no request has is a run's when a run has its trace id, and names the run's kind and name.
//!
//! **By site is one indexed page.** `GET /api/debug/sites` reads the `debug_sites` rows that the
//! index's triggers keep for all three kinds (the index module's doc), the site used last first,
//! and `before=<last>.<id>` is the page after a row the viewer has. `kind` keeps one kind. A dump
//! site's row carries the newest value it dumped, one read on the `dumps_site` index.
//!
//! **The count is exact and has no cap.** `GET /api/debug/count?since=<us>` gives the number of
//! records of the three kinds written after a time, counted on each table's time index. The site
//! rows' counts cover a site's whole history, so they cannot count from a time. The rail polls it,
//! and no page of records is read.
//!
//! **What it spends:** one page of at most [`PAGE_MAX`] records while it is written out, each dump
//! with its bounded tree, and per dump site row one indexed read of its newest dump. A count reads
//! one range of each time index, which grows with the records written since the time it names.

use rusqlite::{Connection, OptionalExtension as _, ToSql, params};
use serde::Serialize;
use serde_json::value::RawValue;

use super::api::{self, PAGE_DEFAULT, PAGE_MAX};
use super::search::{decode, text_match};

/// Every kind of record the page lists.
const KINDS: [&str; 3] = ["dump", "profile", "trace"];

/// One page of `GET /api/debug`.
#[derive(Serialize)]
struct Page {
    /// The last batch this page is complete up to.
    watermark: i64,
    /// The records, newest first.
    records: Vec<Record>,
    /// The `before` that gives the next older page, or `None` when this page has the oldest.
    older: Option<String>,
}

/// One record a `Core\Debug` call left.
#[derive(Serialize)]
struct Record {
    /// The record's id times eight plus its kind's code: unique on the page.
    key: i64,
    /// `dump`, `profile` or `trace`.
    kind: String,
    /// The row's id in its own table.
    id: i64,
    at_us: i64,
    batch: i64,
    trace: String,
    /// The call site, or `None` for a record that has none.
    file: Option<String>,
    line: Option<i64>,
    /// A dump's value tree, as the index keeps it.
    value: Option<Box<RawValue>>,
    /// Whether a dump's value was too large to record.
    elided: bool,
    /// The file a profile or a trace wrote.
    path: Option<String>,
    /// The request the record belongs to.
    request: Option<Request>,
    /// The run the record belongs to, when no request has it.
    run: Option<Run>,
}

/// The request a record belongs to.
#[derive(Serialize)]
struct Request {
    trace: String,
    span: Option<String>,
    method: String,
    path: String,
    status: i64,
}

/// The run a record belongs to.
#[derive(Serialize)]
struct Run {
    trace: String,
    /// `schedule`, `queue` or `command`.
    of: String,
    name: String,
}

/// One page of `GET /api/debug/sites`.
#[derive(Serialize)]
struct Sites {
    /// The last batch this page is complete up to.
    watermark: i64,
    /// The sites, the one used last first.
    sites: Vec<Site>,
    /// The `before` that gives the next page, or `None` when this page has the last site.
    older: Option<String>,
}

/// One kind of record at one call site.
#[derive(Serialize)]
struct Site {
    id: i64,
    kind: String,
    file: String,
    line: i64,
    /// The records of this kind at this site still in the index.
    count: i64,
    first_us: i64,
    last_us: i64,
    /// The newest value a dump site dumped.
    value: Option<Box<RawValue>>,
    /// Whether that value was too large to record.
    elided: bool,
}

/// What `GET /api/debug` was asked for.
#[derive(Debug, Default, PartialEq)]
struct Filter {
    kinds: Vec<&'static str>,
    /// The call site's file and line.
    site: Option<(String, i64)>,
    route: Option<String>,
    /// The `MATCH` expression of `q`.
    text: Option<String>,
    since: Option<i64>,
    before: Option<(i64, i64)>,
    limit: Option<i64>,
}

/// What `GET /api/debug/sites` was asked for.
#[derive(Debug, Default, PartialEq)]
struct SiteFilter {
    kind: Option<&'static str>,
    before: Option<(i64, i64)>,
    limit: Option<i64>,
}

/// `GET /api/debug` with `query`: the status and the JSON body.
pub(crate) fn records(api: &api::Api, query: Option<&str>) -> (hyper::StatusCode, Vec<u8>) {
    match Filter::parse(query.unwrap_or_default()) {
        Ok(filter) => api::answer(api.read(|db| page(db, &filter))),
        Err(message) => api::error(hyper::StatusCode::BAD_REQUEST, &message),
    }
}

/// The answer of `GET /api/debug/count`.
#[derive(Serialize)]
struct Count {
    /// The last batch the count is complete up to.
    watermark: i64,
    /// The records of every kind written after `since`.
    count: i64,
}

/// `GET /api/debug/count` with `query`: the status and the JSON body. `since`, in Unix
/// microseconds, is the one key, and it is required.
pub(crate) fn count(api: &api::Api, query: Option<&str>) -> (hyper::StatusCode, Vec<u8>) {
    match since(query.unwrap_or_default()) {
        Ok(since) => api::answer(api.read(|db| count_since(db, since))),
        Err(message) => api::error(hyper::StatusCode::BAD_REQUEST, &message),
    }
}

/// Reads `since=<us>`, the one key of the count. Any other key is an error.
fn since(text: &str) -> Result<i64, String> {
    let mut since = None;
    for pair in text.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "since" => since = Some(api::number(key, value)?),
            _ => return Err(format!("`{key}` is not a filter of the debug count.")),
        }
    }
    since.ok_or_else(|| "`since` is required: a time in Unix microseconds.".to_owned())
}

/// The records of every kind in [`SOURCES`] written after `since`, with the watermark, in one
/// transaction. Each table is counted on its time index.
fn count_since(db: &mut Connection, since: i64) -> rusqlite::Result<Count> {
    let tx = db.transaction()?;
    let watermark = api::watermark(&tx)?;
    let mut count = 0;
    for source in &SOURCES {
        let sql = format!("SELECT count(*) FROM {} WHERE at_us > ?1", source.table);
        let n: i64 = tx
            .prepare_cached(&sql)?
            .query_row([since], |row| row.get(0))?;
        count += n;
    }
    tx.commit()?;
    Ok(Count { watermark, count })
}

/// `GET /api/debug/sites` with `query`: the status and the JSON body.
pub(crate) fn sites(api: &api::Api, query: Option<&str>) -> (hyper::StatusCode, Vec<u8>) {
    match SiteFilter::parse(query.unwrap_or_default()) {
        Ok(filter) => api::answer(api.read(|db| site_page(db, &filter))),
        Err(message) => api::error(hyper::StatusCode::BAD_REQUEST, &message),
    }
}

/// A kind of record the page lists, or the error that names it.
fn kind(value: &str) -> Result<&'static str, String> {
    KINDS
        .iter()
        .find(|known| **known == value)
        .copied()
        .ok_or_else(|| format!("`{value}` is not a kind of debug record."))
}

/// `<time>.<id or key>`, the cursor of both lists.
fn cursor(value: &str) -> Result<(i64, i64), String> {
    value
        .split_once('.')
        .and_then(|(time, key)| Some((time.parse().ok()?, key.parse().ok()?)))
        .ok_or_else(|| "`before` must be the `older` value of a page.".to_owned())
}

/// `limit`, from 1 to [`PAGE_MAX`].
fn limit(key: &str, value: &str) -> Result<i64, String> {
    let limit = api::number(key, value)?;
    if (1..=PAGE_MAX).contains(&limit) {
        Ok(limit)
    } else {
        Err(format!("`limit` must be from 1 to {PAGE_MAX}."))
    }
}

impl Filter {
    /// Reads `kind`, `file` and `line`, which come together, `route`, `q`, `since`, `before` and
    /// `limit`. Any other key is an error.
    fn parse(text: &str) -> Result<Self, String> {
        let (mut file, mut line) = (None, None);
        let mut filter = Self::default();
        for pair in text.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "kind" => {
                    for one in value.split(',') {
                        filter.kinds.push(kind(one)?);
                    }
                }
                "file" => file = Some(decode(key, value)?),
                "line" => line = Some(api::number(key, value)?),
                "route" => filter.route = Some(decode(key, value)?),
                "q" => filter.text = text_match(&decode(key, value)?),
                "since" => filter.since = Some(api::number(key, value)?),
                "before" => filter.before = Some(cursor(value)?),
                "limit" => filter.limit = Some(limit(key, value)?),
                _ => return Err(format!("`{key}` is not a filter of the debug records.")),
            }
        }
        filter.site = match (file, line) {
            (Some(file), Some(line)) => Some((file, line)),
            (None, None) => None,
            _ => return Err("`file` and `line` name a call site together.".to_owned()),
        };
        Ok(filter)
    }
}

impl SiteFilter {
    /// Reads `kind`, `before` and `limit`. Any other key is an error.
    fn parse(text: &str) -> Result<Self, String> {
        let mut filter = Self::default();
        for pair in text.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "kind" => filter.kind = Some(kind(value)?),
                "before" => filter.before = Some(cursor(value)?),
                "limit" => filter.limit = Some(limit(key, value)?),
                _ => return Err(format!("`{key}` is not a filter of the debug sites.")),
            }
        }
        Ok(filter)
    }
}

/// One table's part of a page: its kind, its code, its select of the [`Record`] columns, and its
/// code in the `search` table when its text is searched.
struct Source {
    kind: &'static str,
    table: &'static str,
    code: i64,
    columns: &'static str,
    /// Whether its rows have a call site.
    sited: bool,
    /// Its table's code in the `search` table's rowids, when its rows are searched.
    searched: Option<i64>,
}

/// Every table the page reads, in the [`Record`] column order.
const SOURCES: [Source; 3] = [
    Source {
        kind: "dump",
        table: "dumps",
        code: 3,
        columns: "'dump', id, at_us, batch, trace, file, line, tree, elided, NULL, writer, seq",
        sited: true,
        searched: Some(3),
    },
    Source {
        kind: "profile",
        table: "profiles",
        code: 0,
        columns: "'profile', id, at_us, batch, trace, nullif(file, ''), 
                  CASE WHEN file = '' THEN NULL ELSE line END, NULL, 0, path, writer, seq",
        sited: true,
        searched: None,
    },
    Source {
        kind: "trace",
        table: "traces",
        code: 6,
        columns: "'trace', id, at_us, batch, trace, nullif(file, ''), 
                  CASE WHEN file = '' THEN NULL ELSE line END, NULL, 0, path, writer, seq",
        sited: true,
        searched: None,
    },
];

/// The select of `source`'s newest rows that `filter` keeps, or `None` when it keeps none. The
/// parameters are those [`page`] binds.
fn part(source: &Source, filter: &Filter) -> Option<String> {
    let Source {
        kind,
        table,
        code,
        columns,
        sited,
        searched,
    } = source;
    if !filter.kinds.is_empty() && !filter.kinds.contains(kind) {
        return None;
    }
    let mut wheres = Vec::new();
    if filter.site.is_some() {
        if !sited {
            return None;
        }
        wheres.push("file = ?4 AND line = ?5".to_owned());
    }
    if filter.text.is_some() {
        let searched = (*searched)?;
        wheres.push(format!(
            "id IN (SELECT rowid / 8 FROM search WHERE search MATCH ?7 AND rowid % 8 = {searched})"
        ));
    }
    if filter.route.is_some() {
        wheres.push("trace IN (SELECT trace FROM requests WHERE route = ?6)".to_owned());
    }
    if filter.since.is_some() {
        wheres.push("batch > ?3".to_owned());
    }
    if filter.before.is_some() {
        wheres.push(format!(
            "at_us <= ?1 AND (at_us < ?1 OR id * 8 + {code} < ?2)"
        ));
    }
    Some(format!(
        "SELECT * FROM (SELECT id * 8 + {code} AS key, {columns} FROM {table} {} \
         ORDER BY at_us DESC, id DESC LIMIT ?8)",
        if wheres.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", wheres.join(" AND "))
        }
    ))
}

/// The page `filter` names, read with the watermark in one transaction.
fn page(db: &mut Connection, filter: &Filter) -> rusqlite::Result<Page> {
    let limit = filter.limit.unwrap_or(PAGE_DEFAULT);
    let parts: Vec<String> = SOURCES
        .iter()
        .filter_map(|source| part(source, filter))
        .collect();
    let tx = db.transaction()?;
    let watermark = api::watermark(&tx)?;
    let mut records = if parts.is_empty() {
        Vec::new()
    } else {
        // `?1` and `?2` are the cursor, `?3` `since`, `?4` and `?5` the site, `?6` the route, `?7`
        // the text and `?8` the rows each part reads. Every part names `?8`, so all eight are bound.
        let sql = format!(
            "WITH t (key, kind, id, at_us, batch, trace, file, line, tree, elided, path, writer, \
             seq) AS ({}) \
             SELECT t.key, t.kind, t.id, t.at_us, t.batch, t.trace, t.file, t.line, t.tree, \
             t.elided, t.path, r.trace, r.span, r.method, r.path, r.status, u.of, u.name \
             FROM t LEFT JOIN requests r ON r.id = coalesce(\
                (SELECT o.id FROM requests o WHERE o.writer = t.writer AND o.seq > t.seq \
                 AND o.trace = t.trace ORDER BY o.seq LIMIT 1), \
                (SELECT o.id FROM requests o WHERE o.trace = t.trace ORDER BY o.id DESC LIMIT 1)) \
             LEFT JOIN runs u ON r.id IS NULL AND u.id = \
                (SELECT v.id FROM runs v WHERE v.trace = t.trace ORDER BY v.id DESC LIMIT 1) \
             ORDER BY t.at_us DESC, t.key DESC LIMIT ?8",
            parts.join(" UNION ALL ")
        );
        let (at, key) = filter.before.unzip();
        let (file, line) = filter.site.clone().unzip();
        let values: [&dyn ToSql; 8] = [
            &at,
            &key,
            &filter.since,
            &file,
            &line,
            &filter.route,
            &filter.text,
            &(limit + 1),
        ];
        let mut statement = tx.prepare_cached(&sql)?;
        statement
            .query_map(values.as_slice(), record)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.commit()?;
    let full = usize::try_from(limit).unwrap_or(usize::MAX);
    let older = (records.len() > full).then(|| {
        records.truncate(full);
        records
            .last()
            .map(|record| format!("{}.{}", record.at_us, record.key))
            .unwrap_or_default()
    });
    Ok(Page {
        watermark,
        records,
        older,
    })
}

/// One [`Record`] from the page's columns, in their order.
fn record(row: &rusqlite::Row<'_>) -> rusqlite::Result<Record> {
    let trace: String = row.get(5)?;
    let tree: Option<String> = row.get(8)?;
    let owner: Option<String> = row.get(11)?;
    let of: Option<String> = row.get(16)?;
    Ok(Record {
        key: row.get(0)?,
        kind: row.get(1)?,
        id: row.get(2)?,
        at_us: row.get(3)?,
        batch: row.get(4)?,
        file: row.get(6)?,
        line: row.get(7)?,
        value: tree.as_deref().map(api::tree),
        elided: row.get(9)?,
        path: row.get(10)?,
        request: match owner {
            Some(trace) => Some(Request {
                trace,
                span: row.get(12)?,
                method: row.get(13)?,
                path: row.get(14)?,
                status: row.get(15)?,
            }),
            None => None,
        },
        run: match of {
            Some(of) => Some(Run {
                trace: trace.clone(),
                of,
                name: row.get(17)?,
            }),
            None => None,
        },
        trace,
    })
}

/// The page of sites `filter` names, read with the watermark in one transaction.
fn site_page(db: &mut Connection, filter: &SiteFilter) -> rusqlite::Result<Sites> {
    let limit = filter.limit.unwrap_or(PAGE_DEFAULT);
    let tx = db.transaction()?;
    let watermark = api::watermark(&tx)?;
    let (time, id) = filter.before.unwrap_or((i64::MAX, i64::MAX));
    let mut sites = {
        let mut statement = tx.prepare_cached(
            "SELECT id, kind, file, line, count, first_us, last_us FROM debug_sites \
             WHERE (last_us, id) < (?1, ?2) AND (?3 IS NULL OR kind = ?3) \
             ORDER BY last_us DESC, id DESC LIMIT ?4",
        )?;
        let mut newest = tx.prepare_cached(
            "SELECT tree, elided FROM dumps WHERE file = ?1 AND line = ?2 \
             ORDER BY at_us DESC, id DESC LIMIT 1",
        )?;
        let mut rows = statement.query(params![time, id, filter.kind, limit + 1])?;
        let mut sites = Vec::new();
        while let Some(row) = rows.next()? {
            let mut site = Site {
                id: row.get(0)?,
                kind: row.get(1)?,
                file: row.get(2)?,
                line: row.get(3)?,
                count: row.get(4)?,
                first_us: row.get(5)?,
                last_us: row.get(6)?,
                value: None,
                elided: false,
            };
            if site.kind == "dump"
                && let Some((tree, elided)) = newest
                    .query_row(params![site.file, site.line], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
                    })
                    .optional()?
            {
                site.value = Some(api::tree(&tree));
                site.elided = elided;
            }
            sites.push(site);
        }
        sites
    };
    tx.commit()?;
    let full = usize::try_from(limit).unwrap_or(usize::MAX);
    let older = (sites.len() > full).then(|| {
        sites.truncate(full);
        sites
            .last()
            .map(|site| format!("{}.{}", site.last_us, site.id))
            .unwrap_or_default()
    });
    Ok(Sites {
        watermark,
        sites,
        older,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debug_filter_reads_its_keys_and_names_a_wrong_one() {
        let filter = Filter::parse(
            "kind=dump&file=src%2FShop%2FOrders.nvs&line=40&route=%2Forders&q=Lamp+%22out+of%22",
        )
        .expect("a valid filter");
        assert_eq!(filter.kinds, ["dump"]);
        assert_eq!(filter.site, Some(("src/Shop/Orders.nvs".to_owned(), 40)));
        assert_eq!(filter.route.as_deref(), Some("/orders"));
        assert_eq!(filter.text.as_deref(), Some("\"Lamp\"* \"out of\""));
        assert!(Filter::parse("kind=log").is_err());
        assert!(Filter::parse("file=a.nvs").is_err());
        assert!(Filter::parse("before=12").is_err());
        assert!(Filter::parse("limit=0").is_err());
        assert!(Filter::parse("order=asc").is_err());
        assert_eq!(
            SiteFilter::parse("kind=dump&before=1700.4&limit=5"),
            Ok(SiteFilter {
                kind: Some("dump"),
                before: Some((1700, 4)),
                limit: Some(5),
            })
        );
        assert!(SiteFilter::parse("kind=dump,profile").is_err());
    }

    #[test]
    fn a_text_keeps_the_dumps_alone_and_a_site_keeps_every_kind() {
        let kept = |query: &str| -> Vec<&str> {
            let filter = Filter::parse(query).expect("a valid filter");
            SOURCES
                .iter()
                .filter(|source| part(source, &filter).is_some())
                .map(|source| source.kind)
                .collect()
        };
        assert_eq!(kept(""), ["dump", "profile", "trace"]);
        assert_eq!(kept("kind=profile"), ["profile"]);
        assert_eq!(kept("kind=trace,dump"), ["dump", "trace"]);
        assert_eq!(kept("file=a.nvs&line=3"), ["dump", "profile", "trace"]);
        assert_eq!(kept("q=Lamp"), ["dump"]);
        assert_eq!(kept("route=%2Forders"), ["dump", "profile", "trace"]);
    }

    #[test]
    fn the_count_needs_since_and_reads_no_other_key() {
        assert_eq!(since("since=1700"), Ok(1700));
        assert!(since("").is_err());
        assert!(since("since=-1").is_err());
        assert!(since("since=1700&kind=dump").is_err());
    }
}
