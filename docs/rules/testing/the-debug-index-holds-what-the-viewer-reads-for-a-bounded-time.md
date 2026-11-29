The index is one SQLite file, `debug/index.sqlite` in the data folder, whose tables hold every query
the viewer makes, and the ingester deletes what is older than `[debug] index_age` or past `[debug]
index_max`, the oldest record first, whether a request or run owns it or not.

| Table | One row per | What the viewer reads it for |
|---|---|---|
| `requests` | recorded request: trace id, start, duration, method, route, path, status, query, dump and log counts, its exception group, the summed duration of its events of each kind (`db_us`, `http_us`, `cache_us`, `session_us`, `file_us`, `gc_us`, `spawn_us`) and `repeats`, the most times one statement ran at one site, and nullable `memory_peak`, `memory_limit`, `handler`, `bytes_in` and `bytes_out`; indexed on start and on `requests_route` (`method`, `route`, `start_us`) | the request list, its filters and time split, the routes view (`rule:testing/the-viewer-answers-per-route-and-per-statement`), and a request's memory, handler and sizes |
| `runs` | `run` line: trace id, `of`, name, start, duration, outcome, nullable memory peak and limit, nullable output bytes, its exception group, and its dump, log and query counts and summed event durations kept by the same triggers as a request's; indexed on start and on (`of`, `name`, `start_us`) | the Runs view (`rule:testing/a-run-is-recorded-like-a-request`) |
| `inputs` | request recorded with its input: query, headers, body, bytes declared, whether the body was read, and the response's headers and body | compare, replay and a test made from the request (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`) |
| `body_parts` | `body` line: trace id, request, response or output, offset, bytes | a body too long for its `request` line, read in offset order, and a run's kept output |
| `tests` | `test` line: trace id, class, name, file, line, outcome, duration, nullable message; indexed on (trace, outcome) | a run's tests (`rule:testing/a-run-records-its-tests-and-its-output`) |
| `snapshots` | the newest `schedule` and `queue` line, one row per kind, as JSON; an older line changes nothing, and the deletion window leaves it | the Schedule page (`rule:testing/the-schedule-and-the-queues-are-snapshots`) |
| `events` | trace event: trace id, kind, label, start, end, status, a `query` event's driver, SQL, rows, the target, and its call site's file, line and file hash, and nullable `outcome`, the event's outcome fields as one JSON object | a request's timeline, and each event's outcome |
| `dumps` | dump: trace id, file, line, the bounded tree; indexed on `dumps_site` (`file`, `line`, `at_us`) | a request's dumps, the stream's dump rows, and the Debug page's dumps of one site |
| `debug_sites` | kind of `Core\Debug` record at one call site: `kind`, `file`, `line`, count, first and last time, kept by the `dumps`, `profiles` and `traces` triggers; a profile or a trace with no call site makes no row | the Debug page's By site tab |
| `profiles` | `profile` line: trace id, the profile file's path, the call site's file and line; indexed on `profiles_site` (`file`, `line`, `at_us`) | a request's profile, and the Debug page's profiles |
| `traces` | `trace` line: trace id, the trace file's path, the call site's file and line; indexed on `traces_site` (`file`, `line`, `at_us`) | the Debug page's traces |
| `coverage` | `coverage` line: trace id, span, each file's lines and counts as JSON | the lines a request ran |
| `copies` | one copy site of a `copies` line: trace id, span, file, line, file hash, reason, copies, units; indexed on `copies_site` (file hash, line) | a request's copies, and the copies at one site |
| `logs` | log record: trace id where it has one, level, message, fields, source file and offset for a tailed line, and `origin` for a server's own line | the log view and its *Server* filter |
| `exceptions` | uncaught exception: trace id, class, message, file, line, group, nullable `frames` and `previous` as JSON with `frames_cut` and `previous_cut`; a nullable `request` and a nullable `run`, so one names its request or its run | a request's or a run's error and its stack (`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`) |
| `exception_groups` | class and throw site: count, first seen, last seen | grouped exceptions |
| `search` | searchable text of one row above, with its table and row id | full-text search |
| `dropped` | `dropped` line: the records and files a writer's share of the spool cap deleted | what was lost before it was read |
| `unparseable`, `quarantine` | `rule:testing/a-bad-line-degrades-and-a-bad-file-is-quarantined`'s records | what was not read |
| `checkpoints`, `meta` | tailed file's checkpoint; the watermark and the schema version | the ingester itself |

**An exception group is a class and the file and line that threw it,** never the message, because a
message carries values and would split one bug into a group per value. A group's count, first seen
and last seen are updated as each exception is inserted, so the grouped view is one indexed read.

**A debug site counts what the index still has.** A `debug_sites` row is kept by triggers on
`dumps`, `profiles` and `traces`, never by the ingester's code: an insert adds one to its kind and
site's count and widens its first and last time, and a delete takes one away, reads the site's new
first or last time on its table's `_site` index when the deleted row held either, and deletes the
row at zero. So the deletion window and a request's own deletion both keep it exact, unlike an
exception group, whose count keeps deleted throws. It costs one row per kind and site, one index
entry per dump, profile and trace, and at most two indexed reads per deleted one.

**Search is one FTS5 table** over a request's path and route, a dump's rendered text, a log message, a
query's SQL and an exception's class and message. Each row names the table and row it came from in
its rowid, the source row's id times eight plus the table's code, and a trigger on each table writes
and deletes its search rows. FTS5 is in the SQLite that `rusqlite`'s bundled build already
compiles, so search costs no new dependency. A secret is already redacted in every record before it is
written (`rule:security/redaction-reaches-the-tools-own-renderings`), so search cannot find one.

**The deletion window.** `[debug] index_age`, `7d` by default, is the oldest record kept, measured
from a request's start, and `[debug] index_max`, 1 GiB by default, is the most bytes of pages in use;
a page a deletion frees is reused, so the file stays near that size. Both are `System` keys. After
each batch the ingester deletes each request that started before `index_age`, with every row that
names its trace id, and each run that ended before it, and then each row that names no recorded
request by its own time. An exception group stays while its last seen is within `index_age`, and its count still
counts deleted requests. A saved filter is the viewer's own and is not in the index, because
discarding the index must lose nothing a person wrote.

**`index_max` bounds every row, in one time order.** A row no request names is one of a run, one
of a command run still going, whose `run` line is written when it ends, or one whose owner never
arrived. While the pages in use are past `index_max`, each step compares the oldest request by its
start, the oldest run by its end and each table's oldest such row, and deletes a batch of the
oldest kind up to the next oldest: a thousand requests with their rows, a thousand runs, or a
thousand rows of one table, so the viewer never waits on a long write. A table's oldest unowned row
is looked up only below the oldest owner's time, where a request's rows are not, so a step reads no
row a request keeps. The order
holds to within one batch of owners. The `body_parts_at` index is the one this costs, one entry per
body part inside the cap.

**A run's rows are loose rows, and a run row goes by its end.** Each row of a run's trace is
deleted by its own time, in the same steps as a row no request names, so a long run loses its
oldest records first and keeps its newest. Only a request deletes its rows with it. A `runs` row
is deleted once `start_us + duration_us` is past `index_age`, and past `index_max` it is one more
head of the time order, timed by its end; it takes its `exceptions` row with it. Its end is not
before any of its rows, so its rows go first and the row last. The `runs_end` index on that
expression serves both lookups, one entry per run inside the cap.

**The index keeps one cut.** `meta`'s `cut_us` is the newest time of any row a time step deleted:
each batch of rows deleted by their own time raises it to that batch's newest. `GET /api/run`
returns `cut_us` for a run that started at or before it, and `null` otherwise, and the run page
then says that records before that time were deleted. That is true of every run that started
before the cut, whether or not it had rows that old. A rebuilt file has no cut until its first such
batch. It costs one `meta` write per batch.

An event's outcome is one JSON column and not
a column per field, because the viewer draws it and never filters or sums on it, and thirteen kinds of
named columns would be mostly empty on every row. Each change that adds a column raises the schema
version once, so the index is rebuilt from the spool.

A schema version in `meta` that the running binary does not know is a cache miss: the file is
discarded and rebuilt from what is still on disk
(`rule:testing/the-ingester-runs-whether-or-not-anyone-is-looking`). So is a file SQLite cannot read.

- **Disk:** at most `index_max`. **Memory:** SQLite's page cache in the service process, never in a
  server.

**Declined:**
- **Grouping exceptions by message.** One bug that puts an id in its message would show as a group per
  id.
- **Keeping the index until a person clears it.** Recorded bodies and dumps hold request data, and a
  debugging aid that keeps them forever is a store of personal data nobody chose to keep.
- **Deleting only owned records past `index_max`.** A long command run's rows have no owner until it
  ends, so they would never be deleted for size: the file would grow without a bound, and each pass
  would delete every request because none of them brings the file under the cap.
- **A count of deleted rows per run.** It needs an `UPDATE` of every run a batch touched, in every
  batch, for a note on the run page that says what the one cut already says.
- **Deleting unowned rows before any request.** A busy command run newer than the server's requests
  would still delete them all. One time order keeps the newest of every kind.
