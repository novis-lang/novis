//! The debug index: one SQLite file, `debug/index.sqlite`, that `nvs debug`'s ingester writes and
//! the viewer reads (`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`).
//!
//! # A cache, opened in its fastest mode
//!
//! The index holds what the spool recorded and nothing else, so losing it loses history and never
//! correctness. [`Index::open`] puts it in write-ahead mode, so the one writer and the viewer's
//! readers do not block each other, with synchronous writes off. A file whose `meta` row `schema`
//! is not [`SCHEMA`], and a file SQLite cannot read, is discarded and created again: what is still
//! in the spool is ingested into the new one.
//!
//! # What the triggers keep
//!
//! The searchable text of a row is written and deleted by triggers on its table, so no insert or
//! delete in the ingester can forget it. A search row's rowid is the source row's id times eight
//! plus its table's code (`requests` 1, `events` 2, `dumps` 3, `logs` 4, `exceptions` 5), so it
//! names the table and the row, and deleting one is a lookup by rowid rather than a scan of the
//! full-text table. A request's dump, log and query
//! counts are kept by triggers too: a request line counts the rows already in, and each row that
//! arrives after it adds one.
//!
//! The same two triggers keep what the request list draws for each row, so no page aggregates
//! events: the summed durations of the request's events by kind (`db_us` for `query`, then
//! `http_us`, `cache_us`, `session_us`, `file_us`, `gc_us` and `spawn_us`), and `repeats`, the
//! most times one statement text ran at one call site in it, the repeat
//! `rule:ide/a-query-lens-shows-what-one-recorded-request-ran-at-a-site` defines. A writer writes a
//! request's line after its events, so the request trigger counts them once. A query that arrives
//! after its request line counts its own statement at its site, on the `events_trace` index, and a
//! query whose request is not in yet costs nothing. Spends: eight integers per request row.
//!
//! A request row also keeps what its line recorded of the program: the memory peak and limit,
//! the handler's name and the body bytes read and written, each null where the line has none.
//! Spends: four integers and one name per request row.
//!
//! A `runs` row is a scheduled job, a queue job or a command run
//! (`rule:testing/a-run-is-recorded-like-a-request`). The same three triggers keep its counts and
//! summed durations as they keep a request's, each with one more indexed update by trace id. The
//! deletion window deletes a run's rows by their own time and the run row by its end. An
//! `exceptions` row names its request or its run. Spends: per run row, what a request row spends,
//! less its path, route and sizes, and one `runs_end` entry.
//!
//! A `debug_sites` row is one kind of `Core\Debug` record at one call site, with its count and its
//! first and last time, which the Debug page's *By site* tab reads as one indexed page
//! ([`super::calls`]). The `dumps`, `profiles` and `traces` triggers keep it, each for its own
//! kind: an insert adds one, and a delete, by the deletion window or a request's, takes one away,
//! reads the site's new first or last time on the table's `_site` index when the deleted row was
//! either, and deletes the row at zero. So a row counts the records still in the index, whatever
//! deleted the others. A profile or a trace with no call site, such as one an older build wrote,
//! makes no row. Spends: per kind and site that recorded, one row; per dump, profile and
//! trace, one `_site` entry, and at most two indexed reads when it is deleted.
//!
//! A `profiles` row and a `traces` row name the file `startProfile` or `startTrace` wrote and the
//! call site that started it. A trace row is written once, when its file is created. Spends: per
//! started profile or trace, one path, one file name and one line.
//!
//! A `connections` row is one line of a WebSocket or event stream connection, its `open` or its
//! `close`, under the upgrading request's trace and span. The close row has the counts, the
//! cause and, in development, the sample of frames as one JSON text. It is deleted with its
//! request's trace or by its own time. Spends: per connection, two rows, and at most
//! 64 KiB of sampled frames.
//!
//! A `tests` row is one test of an `nvs test` run, under the run's trace id, with its outcome,
//! its duration and its message (`rule:testing/a-run-records-its-tests-and-its-output`). It
//! is deleted with its run's trace or by its own time, as an event is. A run's `output` is the
//! bytes it wrote to the terminal, where they were kept, and its newest bytes are one
//! `body_parts` row of `output`. Spends: per test, one row of two names, a site and at most
//! [`nvs_runtime::spool::TEST_MESSAGE_MAX`] of message, and one `tests_trace` entry; per run,
//! one integer, and at most [`nvs_runtime::spool::OUTPUT_MAX`] of output in development.
//!
//! A `snapshots` row is the newest `schedule` or `queue` line, one row per kind, with the line's
//! record as JSON (`rule:testing/the-schedule-and-the-queues-are-snapshots`). A line older than
//! the row changes nothing, so a file read again or out of order never moves it back. The
//! deletion window leaves it, because it is the state now and not history. Spends: two rows,
//! each the size of one snapshot.
//!
//! A `requests` row of a refused request names its cause in `refused`
//! (`rule:testing/a-refused-request-names-its-cause`), and the partial `requests_refused` index
//! has only those rows, ordered by cause and id. Spends: per refused request, one short name and
//! one index entry, and nothing for any other request.
//!
//! A `logs` row the server wrote about itself has no trace id and an `origin`, the part of the
//! server that wrote it, such as `reload`. The Logs page's *Server* filter reads it on the
//! partial `logs_origin` index, which has only those rows. Spends: per log row, one short name
//! or null, and per server line, one index entry.
//!
//! An `events` row keeps the event's outcome, such as a cache read's hit and tier or an outbound
//! call's status and sizes, as one JSON text, null where the line has none. The viewer draws it
//! and never filters or sums on it, so it is one column and not one per field. Spends: per
//! recorded event, at most a few short fields.
//!
//! An outbound event's `peer` and `error` are columns of their own, out of that JSON, because
//! the Outbound page groups and counts by them (`super::summary`). `peer` is what the call
//! reached, such as a host and port, and `error` the class of the error it threw. The partial
//! `events_peer` index has only the rows with a peer, by id, so the page reads outbound calls
//! and no other event. Spends: per outbound event, two short names and one index entry, and
//! nothing for any other event.
//!
//! A `fault` event keeps its cause and message in that JSON, and the partial `events_fault`
//! index has only the `fault` events, by id, so the Errors page's *Faults* tab reads them and no
//! other event (`super::faults`). Spends: per fault, one index entry, and nothing for any other
//! event.
//!
//! An `exceptions` row keeps the uncaught exception's frames and its `previous` chain as two
//! JSON texts, each null where the line has none, and whether either was cut. The viewer draws
//! them and never filters on them, so they are not searched. Spends: per recorded exception, at
//! most 64 frames and 8 links of names, paths and lines.
//!
//! # The viewer's cursor
//!
//! A request's id is `AUTOINCREMENT`, so it only rises, and in the order the batches were
//! committed: [`super::api`] pages the list on it, and an id the viewer holds never names a newer
//! request after the deletion window emptied the table. It costs one `sqlite_sequence` update per
//! ingested request, off the request path. The viewer reads through one connection behind a mutex,
//! which each page's bounded query holds briefly.
//!
//! # The deletion window
//!
//! Only a request deletes its rows with it. A run's rows are loose: each is deleted by its own
//! time, as a row whose owner never arrived is, so a long run loses its oldest records first and
//! keeps its newest. A run row is deleted by its end, `start_us + duration_us`, on the `runs_end`
//! index, with its uncaught exception. Its end is not before any of its rows, so its rows go
//! first and the row last.
//!
//! [`Index::forget`] first deletes what is past `[debug] index_age`: each request that started
//! before it, with every row that names its trace id, and each run that ended before it. Then
//! each row no request names, by its own time, and an exception group once its last seen is.
//!
//! Then, while the pages in use are past `[debug] index_max`, it deletes the oldest records in one
//! time order, whether a request owns them or not. Each step compares the oldest request by its
//! start, the oldest run by its end and each table's oldest row no request names, and deletes one
//! batch of the oldest of them up to the next oldest: a thousand requests with their rows, a
//! thousand runs, or a thousand rows of one table, so a reader never waits on a long write. The
//! order holds to within one batch of requests, because a request's rows are not before its
//! start. Looking up a table's oldest row no request names reads only the rows older than the
//! oldest request or run, so a step never reads the rows the requests keep.
//!
//! **The cut.** Each batch of rows deleted by their own time raises `meta`'s `cut_us` to the
//! newest time it deleted, so `cut_us` is the newest record any time step deleted. `GET /api/run`
//! gives it for a run that started at or before it, and the run page says that the run's records
//! before that time were deleted. A rebuilt file has no cut until its first such batch. Spends:
//! one `meta` write per batch of rows.
//!
//! # A discard keeps the numbers rising
//!
//! [`Index::rebuild`] deletes the file and creates it again, and the new file's watermark and
//! request ids go on from the old file's, so a cursor or a watermark the viewer holds never names
//! a newer row. A file too damaged to read them starts both at the watermark the loop last
//! published.
//!
//! **What it spends:** SQLite's page cache in the service process. On disk, at most `index_max`
//! of pages in use; a page freed by a deletion is reused, so the file stays near its largest size.
//! The `events_site` index, which the editor's recorded lens looks a call site up on
//! (`nvs_lsp::recorded`), is one entry per event inside that cap. The `copies_site` index, which
//! looks up the copies recorded requests made at one copy site, is one entry per site a recorded
//! request copied at, inside the same cap. The `requests_route` index, which the Routes view and
//! the list's method and route filters read, is one entry per request. The `body_parts_at` index,
//! which the deletion window finds a body part no request names on, is one entry per recorded
//! body part, inside the same cap.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

/// The schema this build writes. A file with any other is a cache miss.
pub(crate) const SCHEMA: i64 = 27;

/// How many requests one deletion transaction removes.
const FORGET_BATCH: i64 = 1000;

/// How many rows that no request names one deletion transaction removes from one table.
const FORGET_ROWS: i64 = 1000;

/// The schema, written into a new file.
const CREATE: &str = r"
CREATE TABLE meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;

CREATE TABLE exception_groups (
    id INTEGER PRIMARY KEY,
    class TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    count INTEGER NOT NULL,
    first_us INTEGER NOT NULL,
    last_us INTEGER NOT NULL
);
CREATE UNIQUE INDEX exception_groups_site ON exception_groups (class, file, line);
CREATE INDEX exception_groups_last ON exception_groups (last_us);

CREATE TABLE requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    span TEXT,
    start_us INTEGER NOT NULL,
    duration_us INTEGER NOT NULL,
    method TEXT NOT NULL,
    route TEXT,
    path TEXT NOT NULL,
    status INTEGER NOT NULL,
    queries INTEGER NOT NULL DEFAULT 0,
    dumps INTEGER NOT NULL DEFAULT 0,
    logs INTEGER NOT NULL DEFAULT 0,
    exception_group INTEGER,
    db_us INTEGER NOT NULL DEFAULT 0,
    http_us INTEGER NOT NULL DEFAULT 0,
    cache_us INTEGER NOT NULL DEFAULT 0,
    session_us INTEGER NOT NULL DEFAULT 0,
    file_us INTEGER NOT NULL DEFAULT 0,
    gc_us INTEGER NOT NULL DEFAULT 0,
    spawn_us INTEGER NOT NULL DEFAULT 0,
    repeats INTEGER NOT NULL DEFAULT 0,
    memory_peak INTEGER,
    memory_limit INTEGER,
    handler TEXT,
    bytes_in INTEGER,
    bytes_out INTEGER,
    refused TEXT
);
CREATE UNIQUE INDEX requests_key ON requests (writer, seq);
CREATE INDEX requests_refused ON requests (refused, id) WHERE refused IS NOT NULL;
CREATE INDEX requests_trace ON requests (trace);
CREATE INDEX requests_start ON requests (start_us);
CREATE INDEX requests_batch ON requests (batch);
CREATE INDEX requests_route ON requests (method, route, start_us);

CREATE TABLE runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    of TEXT NOT NULL,
    name TEXT NOT NULL,
    start_us INTEGER NOT NULL,
    duration_us INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    queries INTEGER NOT NULL DEFAULT 0,
    dumps INTEGER NOT NULL DEFAULT 0,
    logs INTEGER NOT NULL DEFAULT 0,
    exception_group INTEGER,
    db_us INTEGER NOT NULL DEFAULT 0,
    http_us INTEGER NOT NULL DEFAULT 0,
    cache_us INTEGER NOT NULL DEFAULT 0,
    session_us INTEGER NOT NULL DEFAULT 0,
    file_us INTEGER NOT NULL DEFAULT 0,
    gc_us INTEGER NOT NULL DEFAULT 0,
    spawn_us INTEGER NOT NULL DEFAULT 0,
    repeats INTEGER NOT NULL DEFAULT 0,
    memory_peak INTEGER,
    memory_limit INTEGER,
    output INTEGER
);
CREATE UNIQUE INDEX runs_key ON runs (writer, seq);
CREATE INDEX runs_trace ON runs (trace);
CREATE INDEX runs_start ON runs (start_us);
CREATE INDEX runs_end ON runs (start_us + duration_us);
CREATE INDEX runs_name ON runs (of, name, start_us);

CREATE TABLE inputs (
    request INTEGER PRIMARY KEY,
    trace TEXT NOT NULL,
    query TEXT NOT NULL,
    headers TEXT NOT NULL,
    body BLOB,
    body_read INTEGER NOT NULL,
    body_declared INTEGER,
    body_cut INTEGER NOT NULL,
    body_chunks INTEGER,
    body_withheld INTEGER NOT NULL,
    body_replaced TEXT,
    body_unchecked INTEGER NOT NULL DEFAULT 0,
    response_headers TEXT,
    response_body BLOB,
    response_read INTEGER,
    response_cut INTEGER,
    response_chunks INTEGER,
    response_withheld INTEGER
);
CREATE INDEX inputs_trace ON inputs (trace);

CREATE TABLE body_parts (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    of TEXT NOT NULL,
    offset INTEGER NOT NULL,
    bytes BLOB NOT NULL
);
CREATE UNIQUE INDEX body_parts_key ON body_parts (writer, seq);
CREATE INDEX body_parts_trace ON body_parts (trace, of, offset);
CREATE INDEX body_parts_at ON body_parts (at_us);

CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL,
    start_us INTEGER NOT NULL,
    end_us INTEGER NOT NULL,
    status INTEGER,
    driver TEXT,
    sql TEXT,
    rows INTEGER,
    target TEXT,
    site_file TEXT,
    site_line INTEGER,
    site_hash TEXT,
    outcome TEXT,
    peer TEXT,
    error TEXT
);
CREATE UNIQUE INDEX events_key ON events (writer, seq);
CREATE INDEX events_peer ON events (id) WHERE peer IS NOT NULL;
CREATE INDEX events_fault ON events (id) WHERE kind = 'fault';
CREATE INDEX events_trace ON events (trace);
CREATE INDEX events_at ON events (at_us);
CREATE INDEX events_site ON events (site_hash, site_line);

CREATE TABLE dumps (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    tree TEXT NOT NULL,
    elided INTEGER NOT NULL
);
CREATE UNIQUE INDEX dumps_key ON dumps (writer, seq);
CREATE INDEX dumps_trace ON dumps (trace);
CREATE INDEX dumps_at ON dumps (at_us);
CREATE INDEX dumps_site ON dumps (file, line, at_us);

CREATE TABLE debug_sites (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    count INTEGER NOT NULL,
    first_us INTEGER NOT NULL,
    last_us INTEGER NOT NULL
);
CREATE UNIQUE INDEX debug_sites_site ON debug_sites (kind, file, line);
CREATE INDEX debug_sites_last ON debug_sites (last_us);

CREATE TABLE profiles (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    path TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL
);
CREATE TABLE traces (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    path TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL
);
CREATE UNIQUE INDEX traces_key ON traces (writer, seq);
CREATE INDEX traces_trace ON traces (trace);
CREATE INDEX traces_at ON traces (at_us);
CREATE INDEX traces_site ON traces (file, line, at_us);
CREATE TABLE tests (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    class TEXT NOT NULL,
    name TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    duration_us INTEGER NOT NULL,
    message TEXT
);
CREATE UNIQUE INDEX tests_key ON tests (writer, seq);
CREATE INDEX tests_trace ON tests (trace, outcome);
CREATE INDEX tests_at ON tests (at_us);
CREATE TABLE connections (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    span TEXT,
    at_us INTEGER NOT NULL,
    of TEXT NOT NULL,
    route TEXT NOT NULL,
    phase TEXT NOT NULL,
    start_us INTEGER NOT NULL,
    duration_us INTEGER NOT NULL,
    frames_in INTEGER NOT NULL,
    frames_out INTEGER NOT NULL,
    cause TEXT,
    message TEXT,
    frames TEXT
);
CREATE UNIQUE INDEX connections_key ON connections (writer, seq);
CREATE INDEX connections_trace ON connections (trace, span);
CREATE INDEX connections_at ON connections (at_us);
CREATE TABLE snapshots (
    kind TEXT PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at_us INTEGER NOT NULL,
    body TEXT NOT NULL
);
CREATE TABLE mails (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    at_us INTEGER NOT NULL,
    endpoint TEXT NOT NULL,
    subject TEXT NOT NULL,
    recipients TEXT NOT NULL,
    message TEXT NOT NULL
);
CREATE UNIQUE INDEX mails_key ON mails (writer, seq);
CREATE INDEX mails_trace ON mails (trace);
CREATE INDEX mails_at ON mails (at_us);

CREATE UNIQUE INDEX profiles_key ON profiles (writer, seq);
CREATE INDEX profiles_trace ON profiles (trace);
CREATE INDEX profiles_at ON profiles (at_us);
CREATE INDEX profiles_site ON profiles (file, line, at_us);

CREATE TABLE coverage (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    span TEXT,
    at_us INTEGER NOT NULL,
    files TEXT NOT NULL,
    elided INTEGER NOT NULL
);
CREATE UNIQUE INDEX coverage_key ON coverage (writer, seq);
CREATE INDEX coverage_trace ON coverage (trace);
CREATE INDEX coverage_at ON coverage (at_us);

CREATE TABLE copies (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    part INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    trace TEXT NOT NULL,
    span TEXT,
    at_us INTEGER NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    hash TEXT NOT NULL,
    reason TEXT NOT NULL,
    copies INTEGER NOT NULL,
    units INTEGER NOT NULL
);
CREATE UNIQUE INDEX copies_key ON copies (writer, seq, part);
CREATE INDEX copies_trace ON copies (trace);
CREATE INDEX copies_at ON copies (at_us);
CREATE INDEX copies_site ON copies (hash, line);

CREATE TABLE logs (
    id INTEGER PRIMARY KEY,
    writer TEXT,
    seq INTEGER,
    source TEXT,
    source_key TEXT,
    offset INTEGER,
    batch INTEGER NOT NULL,
    trace TEXT,
    at_us INTEGER NOT NULL,
    level TEXT NOT NULL,
    message TEXT NOT NULL,
    fields TEXT NOT NULL,
    elided INTEGER NOT NULL,
    lossy INTEGER NOT NULL DEFAULT 0,
    origin TEXT
);
CREATE UNIQUE INDEX logs_key ON logs (writer, seq);
CREATE INDEX logs_origin ON logs (at_us) WHERE origin IS NOT NULL;
CREATE UNIQUE INDEX logs_tailed ON logs (source_key, offset);
CREATE INDEX logs_trace ON logs (trace);
CREATE INDEX logs_at ON logs (at_us);

CREATE TABLE exceptions (
    id INTEGER PRIMARY KEY,
    request INTEGER,
    run INTEGER,
    trace TEXT NOT NULL,
    class TEXT NOT NULL,
    message TEXT NOT NULL,
    file TEXT NOT NULL,
    line INTEGER NOT NULL,
    exception_group INTEGER NOT NULL,
    frames TEXT,
    frames_cut INTEGER NOT NULL DEFAULT 0,
    previous TEXT,
    previous_cut INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX exceptions_trace ON exceptions (trace);
CREATE INDEX exceptions_group ON exceptions (exception_group);

CREATE TABLE dropped (
    id INTEGER PRIMARY KEY,
    writer TEXT NOT NULL,
    seq INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    at_us INTEGER NOT NULL,
    records INTEGER NOT NULL,
    files INTEGER NOT NULL
);
CREATE UNIQUE INDEX dropped_key ON dropped (writer, seq);
CREATE INDEX dropped_at ON dropped (at_us);

CREATE TABLE unparseable (
    id INTEGER PRIMARY KEY,
    batch INTEGER NOT NULL,
    at_us INTEGER NOT NULL,
    source TEXT NOT NULL,
    source_key TEXT NOT NULL,
    offset INTEGER NOT NULL,
    length INTEGER NOT NULL,
    reason TEXT NOT NULL,
    excerpt TEXT NOT NULL,
    lossy INTEGER NOT NULL
);
CREATE UNIQUE INDEX unparseable_key ON unparseable (source_key, offset);
CREATE INDEX unparseable_at ON unparseable (at_us);

CREATE TABLE quarantine (
    path TEXT PRIMARY KEY,
    at_us INTEGER NOT NULL,
    retry_us INTEGER NOT NULL,
    failures INTEGER NOT NULL,
    reason TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE checkpoints (
    path TEXT PRIMARY KEY,
    source_key TEXT NOT NULL,
    offset INTEGER NOT NULL
) WITHOUT ROWID;

CREATE VIRTUAL TABLE search USING fts5 (text);

CREATE TRIGGER requests_search_in AFTER INSERT ON requests BEGIN
    INSERT INTO search (rowid, text)
        VALUES (NEW.id * 8 + 1, NEW.path || ' ' || coalesce(NEW.route, ''));
    UPDATE requests SET
        queries = (SELECT count(*) FROM events WHERE trace = NEW.trace AND kind = 'query'),
        dumps = (SELECT count(*) FROM dumps WHERE trace = NEW.trace),
        logs = (SELECT count(*) FROM logs WHERE trace = NEW.trace),
        (db_us, http_us, cache_us, session_us, file_us, gc_us, spawn_us) = (
            SELECT
                coalesce(sum(CASE kind WHEN 'query' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'http' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'cache' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'session' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'file' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'gc' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'spawn' THEN max(end_us - start_us, 0) END), 0)
            FROM events WHERE trace = NEW.trace
        ),
        repeats = (
            SELECT coalesce(max(n), 0) FROM (
                SELECT count(*) AS n FROM events WHERE trace = NEW.trace AND kind = 'query'
                GROUP BY site_file, site_line, sql
            )
        )
    WHERE id = NEW.id;
END;
CREATE TRIGGER runs_count AFTER INSERT ON runs BEGIN
    UPDATE runs SET
        queries = (SELECT count(*) FROM events WHERE trace = NEW.trace AND kind = 'query'),
        dumps = (SELECT count(*) FROM dumps WHERE trace = NEW.trace),
        logs = (SELECT count(*) FROM logs WHERE trace = NEW.trace),
        (db_us, http_us, cache_us, session_us, file_us, gc_us, spawn_us) = (
            SELECT
                coalesce(sum(CASE kind WHEN 'query' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'http' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'cache' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'session' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'file' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'gc' THEN max(end_us - start_us, 0) END), 0),
                coalesce(sum(CASE kind WHEN 'spawn' THEN max(end_us - start_us, 0) END), 0)
            FROM events WHERE trace = NEW.trace
        ),
        repeats = (
            SELECT coalesce(max(n), 0) FROM (
                SELECT count(*) AS n FROM events WHERE trace = NEW.trace AND kind = 'query'
                GROUP BY site_file, site_line, sql
            )
        )
    WHERE id = NEW.id;
END;
CREATE TRIGGER requests_search_out AFTER DELETE ON requests BEGIN
    DELETE FROM search WHERE rowid = OLD.id * 8 + 1;
END;

CREATE TRIGGER events_search_in AFTER INSERT ON events
    WHEN NEW.sql IS NOT NULL OR NEW.peer IS NOT NULL BEGIN
    INSERT INTO search (rowid, text) VALUES (NEW.id * 8 + 2,
        coalesce(NEW.sql, NEW.label || ' ' || NEW.peer || coalesce(' ' || NEW.error, '')));
END;
CREATE TRIGGER events_count AFTER INSERT ON events WHEN NEW.kind <> 'call' BEGIN
    UPDATE requests SET
        queries = queries + (NEW.kind = 'query'),
        db_us = db_us + CASE NEW.kind WHEN 'query' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        http_us = http_us + CASE NEW.kind WHEN 'http' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        cache_us = cache_us + CASE NEW.kind WHEN 'cache' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        session_us = session_us + CASE NEW.kind WHEN 'session' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        file_us = file_us + CASE NEW.kind WHEN 'file' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        gc_us = gc_us + CASE NEW.kind WHEN 'gc' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        spawn_us = spawn_us + CASE NEW.kind WHEN 'spawn' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        repeats = CASE WHEN NEW.kind = 'query' THEN max(repeats, (
            SELECT count(*) FROM events
            WHERE trace = NEW.trace AND kind = 'query' AND site_file IS NEW.site_file
                AND site_line IS NEW.site_line AND sql IS NEW.sql
        )) ELSE repeats END
    WHERE trace = NEW.trace;
    UPDATE runs SET
        queries = queries + (NEW.kind = 'query'),
        db_us = db_us + CASE NEW.kind WHEN 'query' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        http_us = http_us + CASE NEW.kind WHEN 'http' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        cache_us = cache_us + CASE NEW.kind WHEN 'cache' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        session_us = session_us + CASE NEW.kind WHEN 'session' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        file_us = file_us + CASE NEW.kind WHEN 'file' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        gc_us = gc_us + CASE NEW.kind WHEN 'gc' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        spawn_us = spawn_us + CASE NEW.kind WHEN 'spawn' THEN max(NEW.end_us - NEW.start_us, 0) ELSE 0 END,
        repeats = CASE WHEN NEW.kind = 'query' THEN max(repeats, (
            SELECT count(*) FROM events
            WHERE trace = NEW.trace AND kind = 'query' AND site_file IS NEW.site_file
                AND site_line IS NEW.site_line AND sql IS NEW.sql
        )) ELSE repeats END
    WHERE trace = NEW.trace;
END;
CREATE TRIGGER events_search_out AFTER DELETE ON events
    WHEN OLD.sql IS NOT NULL OR OLD.peer IS NOT NULL BEGIN
    DELETE FROM search WHERE rowid = OLD.id * 8 + 2;
END;

CREATE TRIGGER dumps_search_in AFTER INSERT ON dumps BEGIN
    INSERT INTO search (rowid, text) VALUES (NEW.id * 8 + 3, NEW.tree);
    UPDATE requests SET dumps = dumps + 1 WHERE trace = NEW.trace;
    UPDATE runs SET dumps = dumps + 1 WHERE trace = NEW.trace;
    INSERT INTO debug_sites (kind, file, line, count, first_us, last_us)
        VALUES ('dump', NEW.file, NEW.line, 1, NEW.at_us, NEW.at_us)
        ON CONFLICT (kind, file, line) DO UPDATE SET
            count = count + 1,
            first_us = min(first_us, excluded.first_us),
            last_us = max(last_us, excluded.last_us);
END;
CREATE TRIGGER dumps_search_out AFTER DELETE ON dumps BEGIN
    DELETE FROM search WHERE rowid = OLD.id * 8 + 3;
    UPDATE debug_sites SET
        count = count - 1,
        first_us = CASE WHEN OLD.at_us <= first_us THEN coalesce(
            (SELECT min(at_us) FROM dumps WHERE file = OLD.file AND line = OLD.line), first_us)
            ELSE first_us END,
        last_us = CASE WHEN OLD.at_us >= last_us THEN coalesce(
            (SELECT max(at_us) FROM dumps WHERE file = OLD.file AND line = OLD.line), last_us)
            ELSE last_us END
    WHERE kind = 'dump' AND file = OLD.file AND line = OLD.line;
    DELETE FROM debug_sites
        WHERE kind = 'dump' AND file = OLD.file AND line = OLD.line AND count <= 0;
END;

CREATE TRIGGER profiles_site_in AFTER INSERT ON profiles WHEN NEW.file <> '' BEGIN
    INSERT INTO debug_sites (kind, file, line, count, first_us, last_us)
        VALUES ('profile', NEW.file, NEW.line, 1, NEW.at_us, NEW.at_us)
        ON CONFLICT (kind, file, line) DO UPDATE SET
            count = count + 1,
            first_us = min(first_us, excluded.first_us),
            last_us = max(last_us, excluded.last_us);
END;
CREATE TRIGGER profiles_site_out AFTER DELETE ON profiles WHEN OLD.file <> '' BEGIN
    UPDATE debug_sites SET
        count = count - 1,
        first_us = CASE WHEN OLD.at_us <= first_us THEN coalesce(
            (SELECT min(at_us) FROM profiles WHERE file = OLD.file AND line = OLD.line), first_us)
            ELSE first_us END,
        last_us = CASE WHEN OLD.at_us >= last_us THEN coalesce(
            (SELECT max(at_us) FROM profiles WHERE file = OLD.file AND line = OLD.line), last_us)
            ELSE last_us END
    WHERE kind = 'profile' AND file = OLD.file AND line = OLD.line;
    DELETE FROM debug_sites
        WHERE kind = 'profile' AND file = OLD.file AND line = OLD.line AND count <= 0;
END;

CREATE TRIGGER traces_site_in AFTER INSERT ON traces WHEN NEW.file <> '' BEGIN
    INSERT INTO debug_sites (kind, file, line, count, first_us, last_us)
        VALUES ('trace', NEW.file, NEW.line, 1, NEW.at_us, NEW.at_us)
        ON CONFLICT (kind, file, line) DO UPDATE SET
            count = count + 1,
            first_us = min(first_us, excluded.first_us),
            last_us = max(last_us, excluded.last_us);
END;
CREATE TRIGGER traces_site_out AFTER DELETE ON traces WHEN OLD.file <> '' BEGIN
    UPDATE debug_sites SET
        count = count - 1,
        first_us = CASE WHEN OLD.at_us <= first_us THEN coalesce(
            (SELECT min(at_us) FROM traces WHERE file = OLD.file AND line = OLD.line), first_us)
            ELSE first_us END,
        last_us = CASE WHEN OLD.at_us >= last_us THEN coalesce(
            (SELECT max(at_us) FROM traces WHERE file = OLD.file AND line = OLD.line), last_us)
            ELSE last_us END
    WHERE kind = 'trace' AND file = OLD.file AND line = OLD.line;
    DELETE FROM debug_sites
        WHERE kind = 'trace' AND file = OLD.file AND line = OLD.line AND count <= 0;
END;

CREATE TRIGGER logs_search_in AFTER INSERT ON logs BEGIN
    INSERT INTO search (rowid, text) VALUES (NEW.id * 8 + 4, NEW.message);
    UPDATE requests SET logs = logs + 1 WHERE NEW.trace IS NOT NULL AND trace = NEW.trace;
    UPDATE runs SET logs = logs + 1 WHERE NEW.trace IS NOT NULL AND trace = NEW.trace;
END;
CREATE TRIGGER logs_search_out AFTER DELETE ON logs BEGIN
    DELETE FROM search WHERE rowid = OLD.id * 8 + 4;
END;

CREATE TRIGGER exceptions_search_in AFTER INSERT ON exceptions BEGIN
    INSERT INTO search (rowid, text) VALUES (NEW.id * 8 + 5, NEW.class || ' ' || NEW.message);
END;
CREATE TRIGGER exceptions_search_out AFTER DELETE ON exceptions BEGIN
    DELETE FROM search WHERE rowid = OLD.id * 8 + 5;
END;
";

/// A table whose rows each have a trace id and are deleted in batches by one time.
struct Owner {
    /// The table.
    table: &'static str,
    /// The SQL expression of the time a row is deleted by. An index is on exactly this text.
    time: &'static str,
    /// The tables whose rows that name its trace id are deleted with it.
    rows: &'static [&'static str],
}

/// A request, deleted by its start with every row of [`BY_TRACE`] that names its trace id, and a
/// run, deleted by its end with its uncaught exception. Only a request owns its other rows: the
/// rows of a run are deleted by their own time, as [`unowned`] says.
static OWNERS: [Owner; 2] = [
    Owner {
        table: "requests",
        time: "start_us",
        rows: &BY_TRACE,
    },
    Owner {
        table: "runs",
        time: "start_us + duration_us",
        rows: &["exceptions"],
    },
];

/// The tables whose rows name a trace id, deleted with their request.
const BY_TRACE: [&str; 13] = [
    "inputs",
    "body_parts",
    "events",
    "dumps",
    "mails",
    "profiles",
    "traces",
    "tests",
    "connections",
    "coverage",
    "copies",
    "logs",
    "exceptions",
];

/// The tables whose rows carry their own time, deleted by it when no request names them.
/// A `quarantine` row is not one: it stays while its file fails, and goes once the file is read or
/// is gone.
const BY_TIME: [&str; 13] = [
    "body_parts",
    "events",
    "dumps",
    "mails",
    "profiles",
    "traces",
    "tests",
    "connections",
    "coverage",
    "copies",
    "logs",
    "dropped",
    "unparseable",
];

/// The open index. See the module doc.
pub(crate) struct Index {
    pub(crate) db: Connection,
}

/// The two bounds of `[debug] index_age` and `[debug] index_max`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// The oldest record kept, in microseconds.
    pub(crate) age_us: u64,
    /// The most bytes of pages in use.
    pub(crate) max_bytes: u64,
}

/// What [`Index::forget`] deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Forgotten {
    /// The requests deleted, with every row that names them.
    pub(crate) requests: u64,
}

impl Index {
    /// Opens the index at `path`, creating it, and discarding a file with another schema or one
    /// SQLite cannot read.
    ///
    /// # Errors
    ///
    /// When the file cannot be created or written even after it was discarded.
    pub(crate) fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Ok(index) = Self::open_existing(path) {
            return Ok(index);
        }
        discard(path);
        let db = Connection::open(path)?;
        configure(&db)?;
        db.execute_batch(CREATE)?;
        db.execute(
            "INSERT INTO meta (key, value) VALUES ('schema', ?1), ('watermark', 0)",
            [SCHEMA],
        )?;
        Ok(Self { db })
    }

    /// The index at `path` when it is one this build reads.
    fn open_existing(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        configure(&db)?;
        let schema: Option<i64> = db
            .query_row("SELECT value FROM meta WHERE key = 'schema'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if schema == Some(SCHEMA) {
            Ok(Self { db })
        } else {
            Err(rusqlite::Error::InvalidQuery)
        }
    }

    /// Deletes the file at `path`, which this index has open, and creates it again empty. The
    /// next watermark and request id go on from this file's (the module doc's *A discard keeps the
    /// numbers rising*). Answers the new watermark.
    ///
    /// # Errors
    ///
    /// When the file cannot be deleted, because another process has it open, or cannot be created.
    /// The old file stays open in the first case, and an empty in-memory database stands in for
    /// it in the second, so every write fails and backs off until a discard succeeds.
    pub(crate) fn rebuild(&mut self, path: &Path) -> Result<i64, String> {
        let watermark = self.watermark().unwrap_or(0);
        let sequence = |name: &str| -> i64 {
            self.db
                .query_row(
                    "SELECT seq FROM sqlite_sequence WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or(0)
        };
        let (requests, runs) = (sequence("requests"), sequence("runs"));
        let closed = Connection::open_in_memory().map_err(|err| err.to_string())?;
        drop(std::mem::replace(&mut self.db, closed));
        discard(path);
        if path.exists() {
            self.db = Self::open(path).map_err(|err| err.to_string())?.db;
            return Err(format!(
                "`{}` cannot be deleted. Another program may have it open.",
                path.display()
            ));
        }
        let fresh = Self::open(path).map_err(|err| format!("`{}`: {err}", path.display()))?;
        let next = watermark + 1;
        fresh
            .db
            .execute("UPDATE meta SET value = ?1 WHERE key = 'watermark'", [next])
            .and_then(|_| {
                fresh.db.execute(
                    "INSERT INTO sqlite_sequence (name, seq) VALUES ('requests', ?1), ('runs', ?2)",
                    [requests, runs],
                )
            })
            .map_err(|err| err.to_string())?;
        self.db = fresh.db;
        Ok(next)
    }

    /// The number of the last committed batch, which the viewer is pushed
    /// (`rule:testing/the-ingester-runs-whether-or-not-anyone-is-looking`).
    pub(crate) fn watermark(&self) -> rusqlite::Result<i64> {
        self.db.query_row(
            "SELECT value FROM meta WHERE key = 'watermark'",
            [],
            |row| row.get(0),
        )
    }

    /// Deletes what is past `window` at `now_us`: the module doc's *The deletion window*.
    pub(crate) fn forget(&mut self, window: Window, now_us: u64) -> rusqlite::Result<Forgotten> {
        let cutoff = i64::try_from(now_us.saturating_sub(window.age_us)).unwrap_or(i64::MAX);
        let mut forgotten = Forgotten::default();
        for owner in &OWNERS {
            loop {
                let deleted = self.forget_batch(owner, cutoff)?;
                if owner.table == "requests" {
                    forgotten.requests += deleted;
                }
                if deleted == 0 {
                    break;
                }
            }
        }
        for table in BY_TIME {
            while self.forget_rows(table, cutoff)? > 0 {}
        }
        self.db
            .execute("DELETE FROM exception_groups WHERE last_us < ?1", [cutoff])?;
        while self.bytes_in_use()? > window.max_bytes {
            let deleted = match self.oldest()? {
                Some((Oldest::Owner(owner), until)) => {
                    let deleted = self.forget_batch(owner, until)?;
                    if owner.table == "requests" {
                        forgotten.requests += deleted;
                    }
                    deleted
                }
                Some((Oldest::Unowned(table), until)) => self.forget_rows(table, until)?,
                None => 0,
            };
            if deleted == 0 {
                break;
            }
        }
        Ok(forgotten)
    }

    /// The kind of record whose oldest row is the oldest of all, and the bound one batch of it is
    /// deleted below: the next oldest kind's time plus one, so a tie still deletes. `None` when
    /// the index has no record left to delete.
    ///
    /// A table's oldest row that no request names is looked up only below the oldest request's
    /// start and the oldest run's end, so the lookup reads the rows older than both and never the
    /// rows the requests keep. A request is timed by its start and a run by its end, each on its
    /// own index.
    fn oldest(&self) -> rusqlite::Result<Option<(Oldest, i64)>> {
        let mut heads: Vec<(i64, Oldest)> = Vec::with_capacity(OWNERS.len() + BY_TIME.len());
        for owner in &OWNERS {
            let (table, time) = (owner.table, owner.time);
            let at: Option<i64> = self
                .db
                .query_row(
                    &format!("SELECT {time} FROM {table} ORDER BY {time} LIMIT 1"),
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(at) = at {
                heads.push((at, Oldest::Owner(owner)));
            }
        }
        let below = heads
            .iter()
            .map(|(at, _)| *at)
            .min()
            .map_or(i64::MAX, |at| at.saturating_add(1));
        for table in BY_TIME {
            let at: Option<i64> = self
                .db
                .query_row(
                    &format!(
                        "SELECT at_us FROM {table} WHERE at_us < ?1{} ORDER BY at_us LIMIT 1",
                        unowned(table)
                    ),
                    [below],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(at) = at {
                heads.push((at, Oldest::Unowned(table)));
            }
        }
        heads.sort_unstable_by_key(|(at, _)| *at);
        let mut heads = heads.into_iter();
        Ok(heads.next().map(|(_, oldest)| {
            let until = heads
                .next()
                .map_or(i64::MAX, |(at, _)| at.saturating_add(1));
            (oldest, until)
        }))
    }

    /// Deletes the [`FORGET_ROWS`] oldest rows of `table`, one of [`BY_TIME`], that are older than
    /// `until` and that no request names, in one transaction. A table with a trace id raises
    /// `meta`'s `cut_us` to the newest time it deleted: the module doc's *The cut*. Returns how
    /// many it deleted.
    fn forget_rows(&mut self, table: &str, until: i64) -> rusqlite::Result<u64> {
        let tx = self.db.transaction()?;
        let mut deleted = 0_u64;
        let mut newest: Option<i64> = None;
        {
            let mut statement = tx.prepare(&format!(
                "DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} \
                 WHERE at_us < ?1{} ORDER BY at_us LIMIT ?2) RETURNING at_us",
                unowned(table)
            ))?;
            let mut rows = statement.query(params![until, FORGET_ROWS])?;
            while let Some(row) = rows.next()? {
                deleted += 1;
                newest = newest.max(Some(row.get(0)?));
            }
        }
        if let Some(newest) = newest.filter(|_| has_trace(table)) {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('cut_us', ?1) \
                 ON CONFLICT (key) DO UPDATE SET value = max(value, excluded.value)",
                [newest],
            )?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Deletes the [`FORGET_BATCH`] oldest rows of `owner` whose time is before `cutoff`, with
    /// the rows of its `rows` tables that name their trace ids, in one transaction. Answers how
    /// many it deleted.
    fn forget_batch(&mut self, owner: &Owner, cutoff: i64) -> rusqlite::Result<u64> {
        let (table, time) = (owner.table, owner.time);
        let tx = self.db.transaction()?;
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS doomed (id INTEGER, trace TEXT)")?;
        tx.execute("DELETE FROM temp.doomed", [])?;
        let picked = tx.execute(
            &format!(
                "INSERT INTO temp.doomed (id, trace) \
                 SELECT id, trace FROM {table} WHERE {time} < ?1 ORDER BY {time} LIMIT ?2"
            ),
            params![cutoff, FORGET_BATCH],
        )?;
        if picked == 0 {
            return Ok(0);
        }
        for named in owner.rows {
            tx.execute(
                &format!("DELETE FROM {named} WHERE trace IN (SELECT trace FROM temp.doomed)"),
                [],
            )?;
        }
        tx.execute(
            &format!("DELETE FROM {table} WHERE id IN (SELECT id FROM temp.doomed)"),
            [],
        )?;
        tx.execute("DELETE FROM temp.doomed", [])?;
        tx.commit()?;
        Ok(u64::try_from(picked).unwrap_or(u64::MAX))
    }

    /// The bytes of the pages in use: every page but the free ones.
    fn bytes_in_use(&self) -> rusqlite::Result<u64> {
        let pragma = |name: &str| -> rusqlite::Result<u64> {
            self.db
                .query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, i64>(0))
                .map(|value| u64::try_from(value).unwrap_or(0))
        };
        let pages = pragma("page_count")?.saturating_sub(pragma("freelist_count")?);
        Ok(pages.saturating_mul(pragma("page_size")?))
    }
}

/// What [`Index::oldest`] found oldest.
#[derive(Clone, Copy)]
enum Oldest {
    /// The oldest request by its start, or the oldest run by its end.
    Owner(&'static Owner),
    /// The oldest row that no request names, in a table of [`BY_TIME`].
    Unowned(&'static str),
}

/// Whether `table` has a `trace` column.
fn has_trace(table: &str) -> bool {
    !matches!(table, "dropped" | "unparseable")
}

/// The condition that no request names a row of `table`, one of [`BY_TIME`], as an ` AND …` to
/// append to a `WHERE`. A run's rows are not tested, because each is deleted by its own time. A
/// table without a `trace` column has no owner, so it adds nothing. The test is one lookup on the
/// `requests_trace` index.
fn unowned(table: &str) -> String {
    if has_trace(table) {
        format!(" AND NOT EXISTS (SELECT 1 FROM requests WHERE requests.trace = {table}.trace)")
    } else {
        String::new()
    }
}

/// Write-ahead mode with synchronous writes off: the module doc's *A cache, opened in its fastest
/// mode*.
fn configure(db: &Connection) -> rusqlite::Result<()> {
    db.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))?;
    db.pragma_update(None, "synchronous", "OFF")?;
    Ok(())
}

/// Removes the index at `path` and its write-ahead files. A file that is not there is not an error.
fn discard(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
}
