A debug record reaches the service by being written to a file the writing core owns alone, never over
a socket, and the service reads a spool file only once it has been sealed.

The application therefore opens no listener and makes no outbound connection for this: there is
nothing on the request path but a buffered append to an already-open descriptor, which is cheaper
than a socket write rather than more expensive. It is never `fsync`ed per record — that, and only
that, is what would make this cost milliseconds. Nothing is lost while the service is stopped,
because the files are simply still there when it starts.

**One file per writer, sealed by an atomic rename** at 4 MiB or 250 milliseconds after its first
record, whichever comes first. A writer is one core's thread under `nvs serve` and the one thread of
`nvs run` or `nvs test`, so it needs no lock. Per writer because the server accepts per core, and
`O_APPEND` gives an atomic offset bump and not an atomic large write, so a shared file would tear
records that a dumped object tree easily makes large enough to tear. Sealed by rename because a reader
then never has to ask whether a file is still being written. A writer with no record opens no file and
arms no timer, so an idle server costs nothing here. Deleted after ingest, so this stream needs no
rotation of its own. An unsealed file untouched for a minute is past any live writer's seal, and the
ingester reads it as sealed.

The seal interval is the latency between a dump and its appearing, which is what buys everything
above.

**Where it lives.** `debug/spool/` in the data folder, `<writer>.<n>.open` while written and
`<writer>.<n>.spool` once sealed. `<writer>` is the process id, the process start time and the thread's
index, so a restarted process never reuses a name and the writer id with the line's sequence number is
a dedupe key (`rule:testing/the-ingester-runs-whether-or-not-anyone-is-looking`).

**A spool the server cannot use is in its log.** A server with `[debug] store` on prepares the spool
as it starts. One it cannot create, or one another account owns (`rule:config/ownership-is-the-trust-boundary`), is one `Error` record
at `[log] target`, naming the cause and the ownership check's repair, and the process records nothing.
The log and not standard error, because a service's standard error reaches no one, and the first
request prints nothing more.

**What a line is.** One JSON object per line, with a `kind`: `request` (the request's outcome and,
in `development`, its input and its response,
`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`),
`event` (a trace event, `rule:observability/trace-events-carry-a-kind`, with a `query` event's call
site where the compiler numbered one, `rule:observability/a-query-span-names-its-call-site`), `dump` (a `Core\Debug::dump` record's bounded tree,
`rule:errors/record-transformations`), `log` (a log record of the request, because a development
server logs to its terminal and the viewer has no file to read, or one of the server's own lines), `body` (a part of a recorded body too
long to be written inside its `request` line), `profile` (the file a request's
`Core\Debug::startProfile` writes), `trace` (the file a request's `Core\Debug::startTrace` writes),
`coverage` (the lines a request ran, where `[debug] mode` names
`coverage`), `copies` (the copies a recorded request made, by copy site), `run` (a scheduled job, a
queue job or a command run, `rule:testing/a-run-is-recorded-like-a-request`), `test` (one test of an
`nvs test` run, `rule:testing/a-run-records-its-tests-and-its-output`), `schedule` and `queue` (a
running server's snapshot of its `[[schedule]]` entries and of its queues,
`rule:testing/the-schedule-and-the-queues-are-snapshots`), `connection` (the open and the close
of a WebSocket or event stream connection a request upgraded to,
`rule:concurrency/a-connection-is-a-root-isolate`) and `dropped` (how many
records the cap evicted). Every line but `dropped`, a snapshot and a server's own `log` line carries the trace id, so the viewer joins them. A line is at most
4 MiB; a record that would be longer is written with its tree, its fields or its bodies elided to fit,
and the elision says so. One that is still too long is counted in the next `dropped` line.

Every line has `writer`, `seq` (its number among the writer's lines, from 0), `at_us` (when it was
written, in Unix microseconds), `kind`, and `trace` (32 hex digits) on every kind but `dropped`, `schedule`, `queue` and a server's own `log` line. The
rest is the kind's. A field marked optional is left out when it has no value, and a reader takes a
missing optional field as absent, so a field added later still reads an older spool.

| `kind` | Fields |
|---|---|
| `request` | `start_us`, `duration_us`, `method`, `path` without the query, `status`; optional `span` (the server's span id, the third part of its `traceresponse`), `route`, `exception` (an *exception*, below), `input` (`query`, `headers` as name and value pairs, `body`) and `response` (`headers`, `body`), and, where a program ran, `memory_peak` and `memory_limit` (bytes, read as its context ends), `handler` (the name `Route::handler()` gives, where a route matched) and `bytes_in` (the request body bytes the server read); optional `bytes_out` (the response body bytes, where the head knew the length, as the access line counts them: every answer but a streamed one) and `refused` (the cause of a refused request, `rule:testing/a-refused-request-names-its-cause`) |
| `event` | `event` (one of `rule:observability/trace-events-carry-a-kind`'s kinds), `label`, `start_us`, `end_us`; optional `status` (a `call` exit's checked-return status), `query` (`driver`, `sql`, optional `rows` and `site`), `target` (an `http` event's host and path, a `cache` or `session` event's key, a `file` event's path) and `site` (an `http`, `cache`, `session` or `file` call's site); a `site` has `file`, `line` and `hash`. Optional, the event's outcome: `tier` (`memory` or `redis`) on a `cache` event and `hit` on a `get`, `http_status`, `bytes_out` (the request body's length) and `bytes_in` (the reply body's length, where the call read the whole body) on an `http` event, `bytes` on a `file` event that read or wrote a whole file, and `command` (the program's file name, never its directory or an argument) and `exit` (where the program's `wait()` saw it end) on a `spawn` of a process; `recipients` (the number of `to`, `cc` and `bcc` addresses, once all of them parsed) and `ok` on a `mail` event, and `queue`, `job` (the job's script, as `Core\Queue::push` named it) and `delay_ms` (where the push named a `runAt`) on a `queue` event. On an outbound event (`http`, `mail`, `cache`, `queue`, `ldap`, `imap`, `file_transfer`, `redis`, `transaction` and `migration`), `peer`, what the call reached: an `http` call's host and port, a mail block's name, a cache or rate limit store (`memory` or `shared`), a queue's name, an LDAP, IMAP or file transfer block's name, the address a `Core\Ldap::open` connection dialled, or a transaction's or a schema apply's `[db.<name>]` block, never a path, a key or a value; and on any recorded event that threw, `error`, the class of the error, such as `TimeoutError`. An `http` call that got a reply returned, whatever its status. A `fault` event, the spool's own kind, is a request or run stopped by a panic or a limit, or a TLS connection that failed in it: its `label` and `cause` are `panic`, `memory_limit`, `cpu_time`, `timeout`, `output_limit` or `tls`, and `message` is the error's message, at most 4 KiB. A panic or a limit's event is written beside the `request` or `run` line, and a TLS failure's beside the failed call's event, with the message that names who can fix it |
| `dump` | `file`, `line`, `tree` (the dump's JSON, `null` when elided), `elided` |
| `log` | `level`, `message`, `fields` (an object, empty when elided), `elided`; on a line a running server wrote about itself, `source` (`start`, `reload`, `compile`, `schedule`, `queue` or `lease`) and no `trace`. Such a line printed before the server read `[debug] store` waits in a buffer of at most 256 lines, and the count the buffer dropped is a `dropped` line |
| `body` | `of` (`request`, `response`, or `output` for a run's newest terminal output), `offset` (where its bytes start in the body or the output); optional `text` and `base64`, as in a `body` |
| `profile` | `path` (the profile file's absolute path), `file` and `line` (the `startProfile` call's site, empty and `0` in a line an older build wrote), written when the profile starts |
| `trace` | `path` (the trace file's absolute path), `file` and `line` (the `startTrace` call's site), written once, when the file is created |
| `coverage` | `files` (each file path to each line that ran and its count, empty when elided), `elided`; optional `span` |
| `copies` | `sites` (each with `file`, `line`, `hash`, `reason`, `copies` and `units`, the most units first, empty when elided), `elided`; optional `span` |
| `run` | `of` (`schedule`, `queue` or `command`), `name`, `start_us`, `duration_us`, `outcome` (`ok`, `failed` or `cancelled`); optional `memory_peak`, `memory_limit` and `exception` (`rule:testing/a-run-is-recorded-like-a-request`), and `output` (the bytes it wrote to the terminal, where they were kept, `rule:testing/a-run-records-its-tests-and-its-output`) |
| `test` | `class`, `name` (the method), `file`, `line`, `outcome` (`passed`, `failed`, `skipped` or `flaky`), `duration_us`; optional `message` (the first failure or the skip's reason, at most 4 KiB) (`rule:testing/a-run-records-its-tests-and-its-output`) |
| `schedule` | `entries`, each with `name`, `script`, `armed`; optional `cron`, `on`, `timezone`, `fleet`, `reason` (why it is not armed), `next_us` and `last` (`at_us`, `outcome` of `ran`, `failed` or `not_started`, optional `message`) (`rule:testing/the-schedule-and-the-queues-are-snapshots`) |
| `queue` | `connection`, `queues`, each with `name`, `pending`, `due`, `failed`, `dead` and `dead_jobs` (the newest 20, each with `id`, `job`, `at_us`, `attempts` and `error`) (`rule:testing/the-schedule-and-the-queues-are-snapshots`) |
| `connection` | `of` (`websocket` or `event_stream`), `route`, `phase` (`open` or `close`), `start_us`, `duration_us`, `frames_in`, `frames_out`; optional `span` (the upgrading request's), and on a `close` line `cause` (`peer`, `returned`, `error`, `limit` or `cancelled`), `message` (an `error`'s or a `limit`'s) and, in development, `frames` (the first 32 frames each way, each with `way`, `at_us`, `size`, optional `text` or `base64` of its first 1 KiB, and `cut`) |
| `mail` | a message a `capture = true` block kept (`rule:core-classes/mail-transport`): `endpoint`, `message_id`, `from`, `to`, `subject`, `text`, `auto_submitted`; optional `from_name`, `cc`, `bcc`, `reply_to`, `html_written` (the HTML as the program wrote it), `html` (as sent, its CSS inlined), `kept_css`, `unused_css`, `in_reply_to`, `references`, `unsubscribe`, `bounce_tag`, `attachments` (each with `name`, `type`, `size`, optional `content_id` for an inline one and `base64`) and `elided` (the bodies and the attachment bytes were removed to fit the line). A block that sends writes only its `mail` event, never a `mail` line |
| `dropped` | `records` (lost since the last `dropped` line), `files` (deleted by the cap) |

An *exception* has `class`, `message`, `file` and `line`. It also has optional `frames` (each with
`function`, `file` and `line`), `previous` (each link with `class`, `message`, `file`, `line`,
`frames` and `frames_cut`), `frames_cut` and `previous_cut`
(`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`).

**What a field never holds.** Every field above is a name, a count, a size, a time or a site, so
what the program handled stays off the disk outside `development`'s recorded input. A frame never
holds an argument's value. A `cache`, `session` or `file` event never holds the value read or
written, and a `*Secret` cache or session member records no `target`. An `http` event never holds a
query string, a header value or a body. A `spawn` event's `command` is the program's name and never
its arguments, which may carry a credential. A `mail` event never holds an address, a subject or a
body. A `queue` event never holds the job's payload. No line holds a session id, hashed or not,
because it links one person's requests.

A `body` has `read`, `cut`, and optional `declared` (the length the request declared), `text` (the
bytes, when they are UTF-8), `base64` (the bytes, when they are not), `chunks` and `withheld` (the
bytes were left out because a `secret` field in them could not be found). A recorded body of
at most 64 KiB is written inside its `request` line. A longer one is written in `body` lines of at most
1 MiB each, ahead of its `request` line; its `body` then carries no bytes and says in `chunks` how many
lines do. A response body's lines are written while it is recorded, so it is never held whole. A
request body's are written when the request ends, once each `secret` field is replaced. No line
passes 4 MiB. A
response body is recorded when it is the bytes the program wrote: a file it sent is on disk already,
so its `body` has `read` false and the server reads the file once, to send it.
`nvs_runtime::spool::Line` is
the one type that writes and reads a line, and `crates/nvs-cli/tests/fixtures/debug/one-of-each.spool`
is one line of each kind as the writer writes it.

**The records are at rest, so the spool is guarded like a secret.** The spool and its directory are
created for the service's account alone, in a directory that must pass the same ownership check a
configuration file gets (`rule:config/ownership-is-the-trust-boundary`). A byte cap with oldest-first
eviction is mandatory rather than advisory, because nothing drains the spool while the service is
stopped. `[debug] spool_max`, a `System` key and 256 MiB by default, bounds one process's spool, split evenly between its
writers, and a writer past its share deletes its own oldest sealed file and writes a `dropped` line
with the count. A writer never reads another writer's files, so the cap needs no directory scan.
Because the files are the transport, a container needs none: the developer already mounts the project
directory, and the same property makes the service a viewer for a copied-down spool or a CI artifact.

- **Memory:** one write buffer per writer, held while the writer has an open file, and no queue
  anywhere. **Disk:** at most `spool_max` per process.

`nvs_runtime::spool` is the writer, and `nvs debug` the reader (`crates/nvs-cli/src/debug/ingest.rs`).
Under `nvs serve` each core runs one task that seals its file at the deadline
(`crates/nvs-cli/src/serve.rs`, `seal_the_spool`), and `nvs run` and `nvs test` seal theirs at exit.

**Declined:**
- **A socket collector with the application as its client.** It needs a bounded queue, a background
  drain, a circuit breaker, a retry window, a drop counter, a connect timeout on the request path and
  its own authentication. Every one of those exists only to survive the collector being absent or
  slow, and a file is absent-proof by construction.
- **One file per record.** It costs a create, a write, a close and a later delete per record. On
  Windows real-time antivirus scans each new file on close, and an undrained directory of small files
  takes seconds to enumerate.
- **A cap enforced across every writer's files.** Each seal would scan the directory, and the writers
  would need to agree on which file is oldest.
- **A handler's file and line on its `request` line.** Neither route table keeps the handler's
  declaration site, and adding one puts a string per route in every compiled table for a link the
  viewer can make from the handler's name.
