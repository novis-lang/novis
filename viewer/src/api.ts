// The JSON API `nvs debug` serves under `/api/`. The Rust side owns these shapes
// (`crates/nvs-cli/src/debug/api.rs`, `runs.rs`, `mails.rs`, `stream.rs`, `search.rs`,
// `exceptions.rs`, `summary.rs` and `settings.rs`):
// `crates/nvs-cli/tests/debug_api.rs` writes the files under `test/fixtures/` from a real index, and
// `test/api.test.ts` makes `tsc` check those fixtures against the types here.
//
// Every path is put under the page's base path (`base.ts`), so a page an editor frames reaches the
// API under the same prefix. Every path names the server the viewer shows (`target.ts`), and the
// local service sends it there.

import { createSignal } from "solid-js";
import { under } from "./base.ts";
import { aimed, server } from "./target.ts";

/** The exception a request did not catch: its class and the site of its `throw`. */
export interface Threw {
  class: string;
  file: string;
  line: number;
}

/** One request in the list. `id` rises with every request the index adds. */
export interface RequestRow {
  id: number;
  batch: number;
  trace: string;
  /** The server's span id for the request. `null` on a record an older build wrote. */
  span: string | null;
  start_us: number;
  duration_us: number;
  method: string;
  route: string | null;
  path: string;
  status: number;
  queries: number;
  dumps: number;
  logs: number;
  exception: Threw | null;
  /** The summed durations of its events by kind. Events of one kind can overlap, so a sum may pass `duration_us`. */
  time_us: TimeByKind;
  /** The most times one statement text ran at one call site in it. A value above 1 is a repeated query. */
  repeats: number;
  /** The most memory its program held, in bytes. `null` when no program ran or an older build wrote the record. */
  memory_peak: number | null;
  /** The memory limit its program ran under, in bytes. `null` with no limit. */
  memory_limit: number | null;
  /** The name of the handler that ran it, such as `Shop::show`. `null` when no route matched. */
  handler: string | null;
  /** The request body bytes the server read. */
  bytes_in: number | null;
  /** The response body bytes, when the length was known before it was sent. A streamed response has none. */
  bytes_out: number | null;
  /** Why the server refused the request, such as `csrf`. `null` when it was not refused. */
  refused: Refused | null;
}

/** Why the server refused a request. */
export type Refused =
  | "csrf"
  | "origin"
  | "body_limit"
  | "not_found"
  | "host"
  | "capacity"
  | "method"
  | "malformed"
  | "capability";

/** Every refusal cause, in the order the request list offers them. */
export const REFUSED: Refused[] = ["csrf", "origin", "body_limit", "not_found", "host", "capacity", "method", "malformed", "capability"];

/** A request's summed event durations by kind, in microseconds. The time in its own code is the rest. */
export interface TimeByKind {
  query: number;
  http: number;
  cache: number;
  session: number;
  file: number;
  gc: number;
  spawn: number;
}

/** One page of `GET /api/requests`, newest first. */
export interface RequestPage {
  /** The last committed batch this page is complete up to. */
  watermark: number;
  requests: RequestRow[];
  /** The `before` of the next older page, or `null` when this page has the oldest request. */
  older: number | null;
}

/** What `GET /api/requests` filters on. Every key is optional. */
export interface RequestFilter {
  /** Only requests older than this id. */
  before?: number;
  /** Only requests committed after this batch. */
  since?: number;
  /** Only requests in this trace: 32 lower-case hex digits. */
  trace?: string;
  /** Only the request with this span id: 16 lower-case hex digits. */
  span?: string;
  /** At most this many rows, from 1 to 500. The service gives 100 when it is not set. */
  limit?: number;
  /** Only this HTTP method, in capitals. */
  method?: string;
  /** Only this status code, or a class such as `5xx`. */
  status?: number | `${1 | 2 | 3 | 4 | 5}xx`;
  /** Only this route pattern. */
  route?: string;
  /** Only requests that took at least this many microseconds. */
  min_us?: number;
  /** Only requests whose program held at least this many bytes of memory. */
  min_memory?: number;
  /**
   * Only requests that threw, or only those that did not. A page filtered by `method`, `status`,
   * `route`, `min_us`, `min_memory`, `threw` or `refused` reads at most 20,000 request ids below its cursor, so it
   * can hold fewer rows than `limit` and still have an `older` page.
   */
  threw?: boolean;
  /** Only requests the server refused for this cause, or for any cause with `any`. */
  refused?: Refused | "any";
}

/** What started a run: a schedule, a queue job, or a command such as `nvs run` or `nvs test`. */
export type RunOf = "schedule" | "queue" | "command";

/** How a run ended. */
export type RunOutcome = "ok" | "failed" | "cancelled";

/** One run in the list: a scheduled job, a queue job or a command. `id` rises with every run the
 *  index adds. A run has its own trace id, so the trace id names it. */
export interface RunRow {
  id: number;
  batch: number;
  trace: string;
  of: RunOf;
  /** The schedule's name, the job's script, or the command and its script. */
  name: string;
  start_us: number;
  duration_us: number;
  outcome: RunOutcome;
  queries: number;
  dumps: number;
  logs: number;
  exception: Threw | null;
  time_us: TimeByKind;
  repeats: number;
  /** The most memory it held, in bytes. `null` when the record has none. */
  memory_peak: number | null;
  /** The memory limit it ran under, in bytes. `null` with no limit. */
  memory_limit: number | null;
  /** How many bytes it wrote to the terminal. `null` when its output was not kept. */
  output: number | null;
}

/** How one test of an `nvs test` run came out. */
export type TestOutcome = "passed" | "failed" | "skipped" | "flaky";

/** One test of an `nvs test` run. */
export interface RunTest {
  id: number;
  class: string;
  name: string;
  file: string;
  line: number;
  outcome: TestOutcome;
  duration_us: number;
  /** Why it failed, or why it was skipped. */
  message: string | null;
}

/** The newest bytes a run wrote to the terminal. */
export interface RunOutput {
  /** The bytes, when they are UTF-8. */
  text: string | null;
  /** The bytes as base64, when they are not UTF-8. */
  base64: string | null;
  /** Where the bytes start in everything the run wrote. Above `0`, the older bytes were not kept. */
  offset: number;
  /** How many bytes the run wrote in all. */
  bytes: number;
}

/** One page of `GET /api/runs`, newest first. */
export interface RunPage {
  watermark: number;
  runs: RunRow[];
  /** The `before` of the next older page, or `null` when this page has the oldest run. */
  older: number | null;
}

/** What `GET /api/runs` filters on. Every key is optional. A filtered page reads a bounded range
 *  of ids, as a filtered request page does. */
export interface RunFilter {
  before?: number;
  since?: number;
  limit?: number;
  of?: RunOf;
  /** Only runs with exactly this name. */
  name?: string;
  outcome?: RunOutcome;
  /** Only runs that took at least this many microseconds. */
  min_us?: number;
  /** Only runs that held at least this many bytes of memory. */
  min_memory?: number;
}

/** `GET /api/run`: one run and everything it recorded, each list in time order. */
export interface RunDetail extends Records {
  watermark: number;
  run: RunRow;
  /** Its tests, the failed and flaky ones first, then in the order they ran. */
  tests: RunTest[];
  /** Every test it recorded, counted by outcome. */
  counts: Record<TestOutcome, number>;
  /** The newest bytes it wrote to the terminal. `null` when they were not kept. */
  output: RunOutput | null;
  /** Which lists stopped at their most rows. */
  cut: Records["cut"] & { tests: boolean };
  /** The newest time the index deleted records at, when the run started at or before it, so its records before that time may be gone. */
  cut_us: number | null;
}

/** One page of the run list. */
export function runs(filter: RunFilter = {}, signal?: AbortSignal): Promise<RunPage> {
  const query = requestQuery(filter);
  return get<RunPage>(`/api/runs${query ? `?${query}` : ""}`, signal);
}

/** The newest run of `trace` and its records. A trace with no run is an `ApiError` with status `404`. */
export function run(trace: string, signal?: AbortSignal): Promise<RunDetail> {
  return get<RunDetail>(`/api/run?trace=${encodeURIComponent(trace)}`, signal);
}

/** `GET /api/summary`: the requests and errors of the five minutes before `until_us`. */
export interface Summary {
  until_us: number;
  window_us: number;
  bucket_us: number;
  /** Twelve buckets, oldest first. */
  buckets: { count: number; errors: number }[];
  count: number;
  /** Requests with a status of 500 or more, or that threw. */
  errors: number;
  /** `null` when the window has no request. */
  p50_us: number | null;
  p95_us: number | null;
  max_us: number | null;
  /** The window had more than 10,000 requests, and only the newest are counted. */
  cut: boolean;
}

/** One method and route of `GET /api/routes`. */
export interface RouteFigures {
  method: string;
  /** `null` for the requests no route matched. */
  route: string | null;
  count: number;
  errors: number;
  mean_queries: number;
  max_us: number;
  last_us: number;
  /** Over the route's newest 500 requests. */
  p50_us: number;
  p95_us: number;
  /** How many durations the percentiles stand on. */
  durations: number;
}

/** `GET /api/routes`: the routes of the newest 10,000 requests, at most 200, the most requests first. */
export interface Routes {
  routes: RouteFigures[];
  /** Those requests had more than 200 routes. */
  cut: boolean;
  /** The index has older requests, which are not counted. */
  partial: boolean;
}

/** One query call site of `GET /api/statements`. */
export interface StatementSite {
  file: string;
  line: number;
  hash: string;
  /** The newest statement text that ran there. */
  sql: string;
  count: number;
  total_us: number;
  max_us: number;
  /** How many requests ran a statement there. */
  requests: number;
  /** In how many of them one statement text ran there more than once. */
  repeated: number;
}

/** `GET /api/statements`: the sites of the newest 100,000 events, at most 200, the most total time first. */
export interface Statements {
  statements: StatementSite[];
  /** Those events had more than 200 sites. */
  cut: boolean;
  /** The index has older events, which are not read. */
  partial: boolean;
}

/** `GET /api/health`: what the recording lost, and whether a request can be replayed. */
export interface Health {
  /** How many times a writer recorded that it dropped records. */
  dropped: number;
  dropped_records: number;
  unparseable: number;
  quarantine: number;
  replay: boolean;
}

/** Any JSON value. A dump's tree and a log line's fields are in the JSON rendering of a value. */
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** One frame of a recorded stack: the function and, when it has one, its site. Never a value. */
export interface Frame {
  function: string;
  file?: string;
  line?: number;
}

/** One exception of a `previous` chain: its class, message, site and frames. */
export interface Cause {
  class: string;
  message: string;
  file?: string;
  line?: number;
  frames?: Frame[];
  /** Whether its frames were cut to the innermost 64. */
  frames_cut?: boolean;
}

/** An exception's frames, innermost first, and its `previous` chain, nearest first. A field the
 *  record does not have is left out. */
export interface Stack {
  frames?: Frame[];
  /** Whether the frames were cut to the innermost 64. */
  frames_cut?: boolean;
  previous?: Cause[];
  /** Whether the chain was cut to the nearest 8. */
  previous_cut?: boolean;
}

/** An uncaught exception: its class, its message, the site of its `throw`, and its stack. */
export interface Exception extends Threw, Stack {
  message: string;
}

/** A `query` event's driver, SQL, rows and call site. */
export interface EventQuery {
  driver: string;
  sql: string;
  rows: number | null;
  /** The call that sent the statement, and the hash of its file's text when the program was compiled. */
  site: { file: string; line: number; hash: string } | null;
}

/** The kinds of trace event. A `fault` is a panic, a limit hit or a failed TLS connection, and its label is its cause. */
export type EventKind =
  | "call"
  | "query"
  | "spawn"
  | "gc"
  | "http"
  | "cache"
  | "session"
  | "file"
  | "mail"
  | "queue"
  | "ldap"
  | "imap"
  | "file_transfer"
  | "redis"
  | "transaction"
  | "migration"
  | "fault";

/** One trace event of a request. Its times are Unix microseconds. */
export interface TraceEvent {
  id: number;
  kind: EventKind;
  label: string;
  start_us: number;
  end_us: number;
  /** A call's checked-return status. */
  status: number | null;
  query: EventQuery | null;
  /** What an outbound call, a cache, session or file event was of: the host and path, the key or the file path. */
  target?: string | null;
  /** What the event came to, on the kinds that record it. */
  outcome?: EventOutcome | null;
}

/** What an event came to. Each kind sets only its own fields. */
export interface EventOutcome {
  /** A cache `get`: whether the store had the entry. */
  hit?: boolean;
  /** A cache event: the store it reached. */
  tier?: "memory" | "redis";
  /** An outbound call: the reply's status. */
  http_status?: number;
  /** An outbound call: the reply body's bytes, when the call read the whole body. */
  bytes_in?: number;
  /** An outbound call: the request body's bytes. */
  bytes_out?: number;
  /** A file event: the bytes read or written. */
  bytes?: number;
  /** A process: the program's file name. */
  command?: string;
  /** A process: its exit code. */
  exit?: number;
  /** Sent mail: how many addresses it went to. */
  recipients?: number;
  /** Sent mail: whether the send succeeded. */
  ok?: boolean;
  /** A pushed job: its queue. */
  queue?: string;
  /** A pushed job: its script. */
  job?: string;
  /** A pushed job: how long after the push it is due, in milliseconds. */
  delay_ms?: number;
}

/** One `Core\Debug::dump`: its site and its value tree. */
export interface Dump {
  id: number;
  at_us: number;
  file: string;
  line: number;
  /** `null` when `elided` is set: the tree was too long to record. */
  tree: Json;
  elided: boolean;
}

/** One log line a request wrote. */
export interface LogLine {
  id: number;
  at_us: number;
  level: string;
  message: string;
  fields: Json;
  elided: boolean;
  lossy: boolean;
}

/** A profile file a request's or a run's `Core\Debug::startProfile` wrote. */
export interface ProfileFile {
  id: number;
  at_us: number;
  /** The absolute path on the machine that ran the request. */
  path: string;
}

/** A site where a request or a run copied a value that the compiler could not change in place. */
export interface CopySite {
  id: number;
  file: string;
  line: number;
  /** The BLAKE3 of the file's text when the program was compiled. */
  hash: string;
  /** Why the compiler kept the copy, as a snake-case name. */
  reason: string;
  /** What the reason means and how to remove the copy, or `null` for a reason this build does not know. */
  help: string | null;
  /** How many times the site copied. */
  copies: number;
  /** The entries or bytes those copies copied. */
  units: number;
}

/** That the lines a request or a run ran were counted. `GET /api/coverage?id=` gives the counts. */
export interface CoverageRef {
  id: number;
  /** How many files it ran lines of. */
  files: number;
  /** The record was too long to keep, so it lists no line. */
  elided: boolean;
}

/** `GET /api/coverage`: the lines one request ran. */
export interface CoverageMap {
  id: number;
  trace: string;
  span: string | null;
  start_us: number;
  /** File path to line number to the times it ran. A line that did not run is absent. */
  files: Record<string, Record<string, number>>;
  elided: boolean;
}

/** `GET /api/source`: the text of one file a coverage record names. */
export interface SourceFile {
  file: string;
  text: string;
  /** The file was saved after the request started, so its lines may not match the counts. */
  changed: boolean;
}

/** What a request's page and a run's page both draw: the uncaught exception and the records,
 *  each list in time order, and which lists stopped at the most rows the service sends. */
export interface Records {
  exception: Exception | null;
  events: TraceEvent[];
  dumps: Dump[];
  logs: LogLine[];
  /** The profile files its `Core\Debug::startProfile` calls wrote, in time order. */
  profiles: ProfileFile[];
  /** The sites where it copied a value, the most entries or bytes first. */
  copies: CopySite[];
  /** The lines it ran, when they were counted. */
  coverage: CoverageRef | null;
  cut: { events: boolean; dumps: boolean; logs: boolean; profiles: boolean; copies: boolean };
}

/** The records of one request or one run, with the row they belong to. */
export type OwnedRecords = Records & ({ request: RequestRow } | { run: RunRow });

/** The start and the duration of the request or the run `detail` belongs to. */
export function ownerOf(detail: OwnedRecords): { start_us: number; duration_us: number } {
  return "request" in detail ? detail.request : detail.run;
}

/** One frame of a connection's sample. */
export interface ConnectionFrame {
  /** `in` came from the client, `out` went to it. */
  way: "in" | "out";
  at_us: number;
  /** The whole frame's size in bytes. */
  size: number;
  /** Its first bytes as text, when they are text. */
  text?: string;
  /** Its first bytes as base64, when they are not text. */
  base64?: string;
  /** The frame was longer than what was kept. */
  cut?: boolean;
}

/** The `open` or the `close` line of a WebSocket or event stream connection a request upgraded to. */
export interface ConnectionLine {
  id: number;
  at_us: number;
  of: "websocket" | "event_stream";
  route: string;
  phase: "open" | "close";
  start_us: number;
  duration_us: number;
  frames_in: number;
  frames_out: number;
  /** Why it closed, on a `close` line. */
  cause: "peer" | "returned" | "error" | "limit" | "cancelled" | null;
  message: string | null;
  /** The kept frames, in development only. */
  frames: ConnectionFrame[] | null;
}

/** `GET /api/request`: one request and everything it recorded, each list in time order. */
export interface RequestDetail extends Records {
  watermark: number;
  request: RequestRow;
  /** The lines of the connection it upgraded to, in time order. */
  connections: ConnectionLine[];
  /** What it was sent and what it answered, when a development server recorded them. */
  input: RecordedInput | null;
}

/** The value a recorded header has when the server replaced it. */
export const REDACTED = "[redacted]";

/** A recorded body: its bytes as text when they are UTF-8, as base64 otherwise. */
export interface RecordedBody {
  text: string | null;
  base64: string | null;
  /** The program read it. A body nobody read has no bytes. */
  read: boolean;
  /** It stopped at the recording limit, or a part of it is not in the index. */
  cut: boolean;
  /** It was not recorded because it has a secret. */
  withheld: boolean;
  /** The fields whose values the record replaced with `REDACTED`, such as `password`. Always empty
   *  for a response body. */
  replaced: string[];
  /** It is kept as it was sent, because it is not JSON or a form. A password in it was not looked
   *  for. Always `false` for a response body. */
  unchecked: boolean;
}

/** A request's recorded input and response. */
export interface RecordedInput {
  query: string;
  /** `[name, value]` pairs in the order they arrived. A redacted value is `REDACTED`. */
  headers: [string, string][];
  body: RecordedBody;
  response_headers: [string, string][] | null;
  response_body: RecordedBody | null;
}

/** `GET /api/replay`: where a replay is sent, or `null` when this service was started by hand. */
export interface ReplayTarget {
  target: string | null;
}

/** `POST /api/replay`: the replay's status, and its request when the server named it. */
export interface Replayed {
  status: number;
  trace: string | null;
  span: string | null;
}

/** Every kind of record the stream has. `dropped` and `unparseable` belong to no request. */
export const RECORD_KINDS = ["request", "call", "query", "spawn", "gc", "http", "cache", "session", "file", "mail", "queue", "ldap", "imap", "file_transfer", "redis", "transaction", "migration", "connection", "fault", "dump", "log", "dropped", "unparseable"] as const;

export type RecordKind = (typeof RECORD_KINDS)[number];

/** The request a stream record belongs to. */
export interface RecordOwner {
  trace: string;
  span: string | null;
  method: string;
  path: string;
  status: number;
}

/** One record of `GET /api/stream`, of any kind. */
export interface StreamRecord {
  /** Unique across the stream, and the record's place in `before`. */
  key: number;
  kind: RecordKind;
  at_us: number;
  batch: number;
  trace: string | null;
  /** A request's method and path, an event's label, a dump's `file:line`, a log line's message, or
   *  the first bytes of an unparseable line. */
  text: string;
  /** A log line's level. */
  level: string | null;
  /** A request's status, or a call's checked-return status. */
  status: number | null;
  /** A dump's file, or the file an unparseable line was read from. */
  file: string | null;
  line: number | null;
  /** A log line's fields, a `dropped` row's counts, or why a line was unparseable. */
  fields: Json;
  /** A dump's value tree. `null` for every other kind. */
  value: Json;
  /** Whether a dump's value was too large to record. `null` for every other kind. */
  elided: boolean | null;
  request: RecordOwner | null;
  /** The part of the server that wrote a server's own log line. `null` for every other record. */
  origin: ServerSource | null;
}

/** The parts of a running server that write its own log lines, in the order the Logs page lists them. */
export const SERVER_SOURCES = ["start", "reload", "compile", "schedule", "queue", "lease", "viewer", "remote"] as const;
export type ServerSource = (typeof SERVER_SOURCES)[number];

/** One page of `GET /api/stream`, newest first. */
export interface StreamPage {
  watermark: number;
  records: StreamRecord[];
  /** The `before` of the next older page, `<time>.<key>`, or `null` when this page has the oldest. */
  older: string | null;
}

/** What the stream is filtered on: the part of a stream or log link after `?`. */
export interface StreamFilter {
  /** Only these kinds. Empty is every kind. */
  kinds: RecordKind[];
  /** Only log lines at this level: lower-case letters. */
  level?: string;
  /** Only the server's own log lines: all of them, or one source's. */
  server?: "all" | ServerSource;
  /** Only the records of requests with this route. */
  route?: string;
  /** Only the records of this trace id. */
  trace?: string;
}

/** A page's place in the stream: what arrived after a watermark, or what is older than a record. */
export interface StreamCursor {
  since?: number;
  before?: string;
  limit?: number;
}

/**
 * The query string of `filter`, without the `?`, in a fixed key order. `kind` keeps its commas,
 * because the service splits it on a bare `,`.
 */
export function streamQuery(filter: StreamFilter, cursor: StreamCursor = {}): string {
  const parts: string[] = [];
  if (filter.kinds.length > 0) parts.push(`kind=${filter.kinds.join(",")}`);
  if (filter.level) parts.push(`level=${encodeURIComponent(filter.level)}`);
  if (filter.server) parts.push(`server=${filter.server}`);
  if (filter.route) parts.push(`route=${encodeURIComponent(filter.route)}`);
  if (filter.trace) parts.push(`trace=${encodeURIComponent(filter.trace)}`);
  if (cursor.since !== undefined) parts.push(`since=${cursor.since}`);
  if (cursor.before !== undefined) parts.push(`before=${encodeURIComponent(cursor.before)}`);
  if (cursor.limit !== undefined) parts.push(`limit=${cursor.limit}`);
  return parts.join("&");
}

/** Reads a stream or log link's query into its filter. A kind the stream does not have is left out. */
export function streamFilter(query: string): StreamFilter {
  const params = new URLSearchParams(query);
  const kinds = (params.get("kind") ?? "")
    .split(",")
    .filter((kind): kind is RecordKind => (RECORD_KINDS as readonly string[]).includes(kind));
  const filter: StreamFilter = { kinds };
  for (const key of ["level", "route", "trace"] as const) {
    const value = params.get(key);
    if (value) filter[key] = value;
  }
  const server = params.get("server");
  if (server === "all" || (SERVER_SOURCES as readonly string[]).includes(server ?? "")) {
    filter.server = server as "all" | ServerSource;
  }
  return filter;
}

/** One page of the stream. */
export function stream(filter: StreamFilter, cursor: StreamCursor = {}, signal?: AbortSignal): Promise<StreamPage> {
  const query = streamQuery(filter, cursor);
  return get<StreamPage>(`/api/stream${query ? `?${query}` : ""}`, signal);
}

/** A file the service stopped reading, and when it tries again. Times are Unix microseconds. */
export interface QuarantinedFile {
  path: string;
  at_us: number;
  retry_us: number;
  /** Failures in a row. */
  failures: number;
  reason: string;
}

/** `GET /api/quarantine`, the newest failure first. */
export function quarantine(signal?: AbortSignal): Promise<{ files: QuarantinedFile[] }> {
  return get<{ files: QuarantinedFile[] }>("/api/quarantine", signal);
}

/** One record a search matched. `snippet` marks each matched word with U+0002 before and U+0003 after. */
export interface SearchHit {
  kind: "request" | "query" | "dump" | "log" | "exception";
  id: number;
  at_us: number;
  snippet: string;
}

/** The matches of one request, or one match that belongs to no request. */
export interface SearchGroup {
  request: RequestRow | null;
  /** In time order. */
  hits: SearchHit[];
  /** The matches past the ones listed. */
  more: number;
}

/** One page of `GET /api/search`, newest group first. */
export interface SearchResults {
  watermark: number;
  groups: SearchGroup[];
  /** The `before` of the next page, or `null` when this page has the last group. */
  older: string | null;
  /** The request the search names, when it is a trace id alone and one request has it. */
  opens: { trace: string; span: string | null } | null;
}

/** One page of a search. A search the service cannot read is an `ApiError` with status `400`. */
export function search(q: string, before?: string, signal?: AbortSignal): Promise<SearchResults> {
  const params = new URLSearchParams({ q });
  if (before !== undefined) params.set("before", before);
  return get<SearchResults>(`/api/search?${params}`, signal);
}

/** A piece of a search snippet: plain text, or a matched word. */
export interface SnippetPart {
  text: string;
  match: boolean;
}

/** Splits a snippet at its U+0002 and U+0003 marks. An empty piece is left out. */
export function snippetParts(snippet: string): SnippetPart[] {
  const parts: SnippetPart[] = [];
  let match = false;
  let text = "";
  for (const ch of snippet) {
    if (ch === "\u0002" || ch === "\u0003") {
      if (text) parts.push({ text, match });
      text = "";
      match = ch === "\u0002";
    } else text += ch;
  }
  if (text) parts.push({ text, match });
  return parts;
}

/** One group of `GET /api/exceptions`: every uncaught throw of one class at one site. */
export interface ExceptionGroup {
  id: number;
  class: string;
  file: string;
  line: number;
  count: number;
  first_us: number;
  last_us: number;
  /** The newest throw's message. */
  message: string | null;
  /** Throws in 24 equal spans from `first_us` to `last_us`. */
  chart: number[];
  /** The routes of the newest throws, newest first, at most 5. */
  routes: string[];
  /** True when throws older than the newest 1000 are not in `chart` and `routes`. */
  sampled: boolean;
}

/** One page of `GET /api/exceptions`. A group changes in place, so a new watermark loads the first
 *  page again. */
export interface ExceptionPage {
  watermark: number;
  groups: ExceptionGroup[];
  /** The `before` of the next page, or `null` when this page has the last group. */
  older: string | null;
}

/** What names one group: its class and the site of its `throw`. */
export type ExceptionKey = Threw;

/** One page of `GET /api/exceptions?class=&file=&line=`: the group and its requests, newest first. */
export interface ExceptionRequests {
  watermark: number;
  group: ExceptionGroup;
  /** The frames and the chain of the group's latest throw. */
  latest: Stack;
  requests: RequestRow[];
  /** The newest runs that threw it, at most `limit`. Only the first page has them. */
  runs: RunRow[];
  /** The `before` of the next page, or `null` when this page has the oldest request. */
  older: number | null;
}

/** The query string that names `key`, without the `?`, in a fixed key order. */
export function exceptionQuery(key: ExceptionKey): string {
  return `class=${encodeURIComponent(key.class)}&file=${encodeURIComponent(key.file)}&line=${key.line}`;
}

/** Reads an exceptions link's query into the group it names, or `null` when it names none. */
export function exceptionKey(query: string): ExceptionKey | null {
  const params = new URLSearchParams(query);
  const cls = params.get("class");
  const file = params.get("file");
  const line = Number(params.get("line"));
  if (!cls || !file || !Number.isInteger(line) || line < 1) return null;
  return { class: cls, file, line };
}

/** One page of the exception groups. */
export function exceptions(before?: string, signal?: AbortSignal): Promise<ExceptionPage> {
  return get<ExceptionPage>(before === undefined ? "/api/exceptions" : `/api/exceptions?before=${encodeURIComponent(before)}`, signal);
}

/** One page of the requests of the group `key` names. A group that is not there is an `ApiError`
 *  with status `404`. */
export function exceptionRequests(key: ExceptionKey, before?: number, signal?: AbortSignal): Promise<ExceptionRequests> {
  const tail = before === undefined ? "" : `&before=${before}`;
  return get<ExceptionRequests>(`/api/exceptions?${exceptionQuery(key)}${tail}`, signal);
}

/** What stopped a request or a run, or what failed in it. */
export const FAULT_CAUSES = ["panic", "memory_limit", "cpu_time", "timeout", "output_limit", "tls"] as const;

export type FaultCause = (typeof FAULT_CAUSES)[number];

/** One fault of `GET /api/faults`: a request or a run stopped by a panic or a limit, or a TLS connection that failed. */
export interface Fault {
  id: number;
  at_us: number;
  /** The cause, or `null` for a fault an older build wrote with none. */
  cause: FaultCause | null;
  message: string | null;
  /** The request the fault happened in, or `null` when it happened in a run. */
  request: RecordOwner | null;
  /** The run the fault happened in, or `null` when it happened in a request. */
  run: { trace: string; of: RunOf; name: string } | null;
}

/** `GET /api/faults`: one page of faults, newest first. */
export interface FaultPage {
  watermark: number;
  faults: Fault[];
  /** The `before` of the next older page, or `null` when this page has the oldest. */
  older: number | null;
}

/** One page of faults, newest first, of one cause when `cause` is given, older than `before` when it is given. */
export function faults(cause?: FaultCause, before?: number, signal?: AbortSignal): Promise<FaultPage> {
  const params = new URLSearchParams();
  if (cause) params.set("cause", cause);
  if (before !== undefined) params.set("before", String(before));
  const q = params.toString();
  return get<FaultPage>(q ? `/api/faults?${q}` : "/api/faults", signal);
}

/** The kinds of record a `Core\Debug` call leaves, which the Debug page lists. */
export const DEBUG_KINDS = ["dump", "profile", "trace"] as const;

export type DebugKind = (typeof DEBUG_KINDS)[number];

/** One record of `GET /api/debug`: a dump, a profile or a trace, with the request or the run it
 *  belongs to. */
export interface DebugRecord {
  /** Unique on the page, and the record's place in `before`. */
  key: number;
  kind: DebugKind;
  /** The row's id in its own kind: a profile's id downloads it. */
  id: number;
  at_us: number;
  batch: number;
  trace: string;
  /** The call site. `null` for a profile or a trace an older build wrote, which has none. */
  file: string | null;
  line: number | null;
  /** A dump's value tree. */
  value: Json;
  /** Whether a dump's value was too large to record. */
  elided: boolean;
  /** A profile's or a trace's file, on the machine that ran it. */
  path: string | null;
  request: RecordOwner | null;
  /** The run the record belongs to, when no request has it. */
  run: { trace: string; of: RunOf; name: string } | null;
}

/** One page of `GET /api/debug`, newest first. */
export interface DebugPage {
  watermark: number;
  records: DebugRecord[];
  /** The `before` of the next older page, `<time>.<key>`, or `null` when this page has the oldest. */
  older: string | null;
}

/** What the Debug page's Newest tab is filtered on: the part of its link after `?`. */
export interface DebugFilter {
  /** Only these kinds. Empty is every kind. */
  kinds: DebugKind[];
  /** Only the records of this call site. */
  file?: string;
  line?: number;
  /** Only the records of requests with this route. */
  route?: string;
  /** Only the dumps whose value has these words. */
  q?: string;
}

/** The query string of `filter`, without the `?`, in a fixed key order. */
export function debugQuery(filter: DebugFilter, cursor: StreamCursor = {}): string {
  const parts: string[] = [];
  if (filter.kinds.length > 0) parts.push(`kind=${filter.kinds.join(",")}`);
  if (filter.file && filter.line !== undefined) parts.push(`file=${encodeURIComponent(filter.file)}&line=${filter.line}`);
  if (filter.route) parts.push(`route=${encodeURIComponent(filter.route)}`);
  if (filter.q) parts.push(`q=${encodeURIComponent(filter.q)}`);
  if (cursor.since !== undefined) parts.push(`since=${cursor.since}`);
  if (cursor.before !== undefined) parts.push(`before=${encodeURIComponent(cursor.before)}`);
  if (cursor.limit !== undefined) parts.push(`limit=${cursor.limit}`);
  return parts.join("&");
}

/** Reads a Debug link's query into its filter. A kind the page does not have is left out, and a
 *  site is kept only with both its file and its line. */
export function debugFilter(query: string): DebugFilter {
  const params = new URLSearchParams(query);
  const kinds = (params.get("kind") ?? "").split(",").filter((kind): kind is DebugKind => (DEBUG_KINDS as readonly string[]).includes(kind));
  const filter: DebugFilter = { kinds };
  const file = params.get("file");
  const line = Number(params.get("line"));
  if (file && Number.isInteger(line) && line > 0) {
    filter.file = file;
    filter.line = line;
  }
  const route = params.get("route");
  if (route) filter.route = route;
  const q = params.get("q");
  if (q) filter.q = q;
  return filter;
}

/** One page of the debug records. */
export function debugRecords(filter: DebugFilter, cursor: StreamCursor = {}, signal?: AbortSignal): Promise<DebugPage> {
  const query = debugQuery(filter, cursor);
  return get<DebugPage>(`/api/debug${query ? `?${query}` : ""}`, signal);
}

/** One kind of record at one call site, with how many the index has and its newest value. */
export interface DebugSite {
  id: number;
  kind: DebugKind;
  file: string;
  line: number;
  count: number;
  first_us: number;
  last_us: number;
  /** The newest value a dump site dumped. `null` for a profile or a trace site. */
  value: Json;
  elided: boolean;
}

/** The answer of `GET /api/debug/count`: the exact number of records of every kind written after
 *  `since`, with no cap. */
export interface DebugCount {
  watermark: number;
  count: number;
}

/** The number of debug records written after `since`, in Unix microseconds. */
export function debugCount(since: number, signal?: AbortSignal): Promise<DebugCount> {
  return get<DebugCount>(`/api/debug/count?since=${since}`, signal);
}

/** One page of `GET /api/debug/sites`, the site used last first. A site changes in place, so a new
 *  watermark loads the first page again. */
export interface DebugSites {
  watermark: number;
  sites: DebugSite[];
  /** The `before` of the next page, or `null` when this page has the last site. */
  older: string | null;
}

/** One page of the debug sites. */
export function debugSites(before?: string, signal?: AbortSignal): Promise<DebugSites> {
  return get<DebugSites>(before === undefined ? "/api/debug/sites" : `/api/debug/sites?before=${encodeURIComponent(before)}`, signal);
}

/** The view a saved filter opens. */
export type SavedView = "requests" | "stream" | "log" | "search" | "exceptions";

/** A saved filter: its name, its view, and the part of the view's link after `?`. */
export interface SavedFilter {
  name: string;
  view: SavedView;
  query: string;
}

/** Every editor preset the settings offer, and `custom` for a template. */
export const EDITORS = ["vscode", "vscode-insiders", "vscodium", "cursor", "zed", "idea", "phpstorm", "custom"] as const;

export type Editor = (typeof EDITORS)[number];

/** A path prefix the program recorded, and the prefix the editor's machine has instead. */
export interface PathMapping {
  from: string;
  to: string;
}

/** The viewer's settings file. `PUT` replaces it whole. */
export interface Settings {
  editor: Editor;
  /** The link template of `custom`, with `{file}`, `{line}` and `{column}`. Only with `custom`. */
  editor_template?: string;
  /** At most 20. */
  path_mappings: PathMapping[];
  theme: "system" | "dark" | "light";
  filters: SavedFilter[];
  /** The developer's own servers, beside the project's `[[debug.server]]` entries. */
  servers?: OwnServer[];
}

/** A server the developer added to their own list, with the keys of a `[[debug.server]]` entry. */
export interface OwnServer {
  name: string;
  /** `host:port`. */
  address: string;
  group?: string;
  /** `sha256:<base64>`, the server's certificate key. Without it the web's certificate authorities check the server. */
  fingerprint?: string;
}

/** One server in `GET /api/servers`. */
export interface ServerEntry {
  name: string;
  address: string;
  group: string | null;
  fingerprint: string | null;
  /** `project` for a `[[debug.server]]` entry, `own` for the developer's own. */
  from: "project" | "own";
  /** The file and line of a project entry. */
  file: string | null;
  line: number | null;
}

/** `GET /api/servers`: every server this machine reaches, and the developer's public key. */
export interface ServerList {
  servers: ServerEntry[];
  /** The developer's own entries whose name a project entry also has. */
  hidden: string[];
  /** `ed25519:<base64>`, or `null` before `nvs debug key` ran. */
  key: string | null;
  /** Why the developer's own list cannot be read. */
  problem: string | null;
}

/** The servers this machine reaches. Always asked of this machine. */
export function servers(signal?: AbortSignal): Promise<ServerList> {
  return get<ServerList>("/api/servers", signal);
}

/** The names `[debug.remote] allow` lets a capture record. */
export const RECORDS = ["requests", "headers", "bodies", "dumps", "queries"] as const;
export type Record_ = (typeof RECORDS)[number];

/** What a server lets a capture record, and for how long at most. */
export interface Ceiling {
  allow: Record_[];
  max_window_seconds: number;
}

/** One armed capture. `id` is `<pid>-<n>`. */
export interface ArmedCapture {
  id: string;
  /** The name of the key that armed it. `local` on this machine. */
  key: string;
  /** Its scope as the log writes it, such as `route /users/{id}`. */
  scope: string;
  records: Record_[];
  seconds_left: number;
  /** The requests it may still record, or `null` without a count. */
  remaining: number | null;
  /** The server it is armed on, on a group's page. */
  server?: string;
}

/** One capture that ended since the last list. */
export interface EndedCapture {
  id: string;
  key: string;
  scope: string;
  end: "window" | "count" | "disarm" | "key_removed";
  server?: string;
}

/** `GET /api/captures`. `ceiling` is `null` where the server has no `[debug.remote]` block. */
export interface Captures {
  armed: ArmedCapture[];
  ended: EndedCapture[];
  ceiling: Ceiling | null;
}

/** Which requests a capture records. */
export type CaptureScope =
  | { kind: "everything" }
  | { kind: "route"; pattern: string }
  | { kind: "session"; id: string }
  | { kind: "header"; name: string; value: string }
  | { kind: "share"; percent: number }
  | { kind: "point"; name: string };

/** The body of `POST /api/captures`. */
export interface CaptureArm {
  scope: CaptureScope;
  records: Record_[];
  seconds: number;
  count?: number;
}

/** What each server of the data folder said to an arm: its capture's id, or why it refused. */
export interface ArmReply {
  servers: Array<{ pid: number; id?: string; refused?: string; limit?: string | null }>;
}

/** The armed captures of the server the viewer shows, and its ceiling. */
export function captures(signal?: AbortSignal): Promise<Captures> {
  return get<Captures>("/api/captures", signal);
}

/** Arms a capture on the server the viewer shows. */
export function arm(body: CaptureArm): Promise<ArmReply> {
  return send<ArmReply>("POST", "/api/captures", body);
}

/** Ends the capture `id` early. */
export function disarm(id: string): Promise<{ ended: boolean }> {
  return send<{ ended: boolean }>("DELETE", `/api/captures/${encodeURIComponent(id)}`, undefined);
}

/** What one server of a group answered: its own keys, or why it is missing. */
export type GroupMember = { missing: string } | { [key: string]: unknown; missing?: undefined };

/** `GET /api/requests?group=<name>`: each server's newest page, merged newest first. */
export interface GroupRequests {
  requests: Array<RequestRow & { server: string }>;
  servers: Record<string, GroupMember>;
}

/** `GET /api/captures?group=<name>`: each server's captures, merged. */
export interface GroupCaptures {
  armed: ArmedCapture[];
  ended: EndedCapture[];
  servers: Record<string, GroupMember & { ceiling?: Ceiling | null }>;
}

/** The newest requests of every server of `group`. */
export function groupRequests(group: string, signal?: AbortSignal): Promise<GroupRequests> {
  return get<GroupRequests>(`/api/requests?group=${encodeURIComponent(group)}`, signal);
}

/** Why no server armed a capture, read from an arm's reply, or `null` when one armed it or the
 *  value is not such a reply. */
export function refusals(reply: unknown): string | null {
  if (typeof reply !== "object" || !reply || !("servers" in reply) || !Array.isArray(reply.servers)) return null;
  const all = reply.servers as ArmReply["servers"];
  const refused = all.filter((one) => one.refused);
  if (refused.length === 0 || refused.length < all.length) return null;
  return refused.map((one) => (one.limit ? `${one.refused} The setting \`${one.limit}\` limits this.` : one.refused)).join(" ");
}

/** The narrowest ceiling of `ceilings`: what every server allows, for the shortest window. A group
 *  arms one capture on each server, so the dialog offers only this. */
export function narrowest(ceilings: Array<Ceiling | null | undefined>): Ceiling | null {
  const known = ceilings.filter((one): one is Ceiling => !!one);
  if (known.length === 0) return null;
  return {
    allow: RECORDS.filter((name) => known.every((one) => one.allow.includes(name))),
    max_window_seconds: Math.min(...known.map((one) => one.max_window_seconds)),
  };
}

/** The captures of every server of `group`. */
export function groupCaptures(group: string, signal?: AbortSignal): Promise<GroupCaptures> {
  return get<GroupCaptures>(`/api/captures?group=${encodeURIComponent(group)}`, signal);
}

/** Arms the same capture on every server of `group`. */
export function armGroup(group: string, body: CaptureArm): Promise<{ servers: Record<string, GroupMember> }> {
  return send("POST", `/api/captures?group=${encodeURIComponent(group)}`, body);
}

/** `GET /api/settings`. */
export function settings(signal?: AbortSignal): Promise<Settings> {
  return get<Settings>("/api/settings", signal);
}

/** `PUT /api/settings` with the whole settings. Gives the settings as the service kept them. */
export function saveSettings(next: Settings): Promise<Settings> {
  return send<Settings>("PUT", "/api/settings", next);
}

/** One message a `[mail.<name>] capture = true` block kept, in the mail list. `id` rises with every
 *  message the index adds. */
export interface MailRow {
  id: number;
  batch: number;
  /** The trace id of the request or run that sent it. */
  trace: string;
  /** When it was sent, in microseconds since the epoch. */
  at_us: number;
  /** The name of the `[mail.<name>]` block. */
  endpoint: string;
  subject: string;
  /** The `to` addresses, joined by `, `. */
  recipients: string;
}

/** One page of `GET /api/mails`, newest first. */
export interface MailPage {
  watermark: number;
  mails: MailRow[];
  /** The `before` of the next older page, or `null` when this page has the oldest message. */
  older: number | null;
}

/** Where `GET /api/mails` starts. Every key is optional. */
export interface MailFilter {
  before?: number;
  since?: number;
  limit?: number;
}

/** One attachment of a kept message. One with `content_id` is an image the HTML shows inline. */
export interface MailAttachment {
  name: string;
  type: string;
  content_id?: string;
  /** Its size in bytes. */
  size: number;
  base64: string;
}

/** A kept message whole. An optional field is missing from the JSON when the message has none. */
export interface MailMessage {
  endpoint: string;
  message_id: string;
  from: string;
  from_name?: string;
  to: string[];
  cc?: string[];
  bcc?: string[];
  reply_to?: string;
  subject: string;
  text: string;
  /** The HTML as the program wrote it. */
  html_written?: string;
  /** The HTML as it was sent, with its CSS inlined. */
  html?: string;
  /** The CSS rules left in a `<style>` element. */
  kept_css?: string[];
  /** The kept rules that matched no element. */
  unused_css?: string[];
  attachments?: MailAttachment[];
  in_reply_to?: string;
  references?: string[];
  unsubscribe?: string;
  auto_submitted: boolean;
  bounce_tag?: string;
  /** True when the bodies and the attachments' bytes were removed because the record was too long. */
  elided?: boolean;
}

/** `GET /api/mail`: one kept message. */
export interface MailDetail {
  watermark: number;
  id: number;
  trace: string;
  at_us: number;
  message: MailMessage;
}

/** One page of the mail list. */
export function mails(filter: MailFilter = {}, signal?: AbortSignal): Promise<MailPage> {
  const query = requestQuery(filter);
  return get<MailPage>(`/api/mails${query ? `?${query}` : ""}`, signal);
}

/** The kept message `id`. An id with no message is an `ApiError` with status `404`. */
export function mail(id: number, signal?: AbortSignal): Promise<MailDetail> {
  return get<MailDetail>(`/api/mail?id=${id}`, signal);
}

/** `POST /api/index/discard`: deletes the index and starts an empty one. */
export function discardIndex(): Promise<{ watermark: number }> {
  return send<{ watermark: number }>("POST", "/api/index/discard", {});
}

/** An answer that is not `200`, with the message the service sent. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

/** The query string of `filter`, without the `?`. */
export function requestQuery(filter: RequestFilter | RunFilter): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(filter)) {
    if (value !== undefined) params.set(key, String(value));
  }
  return params.toString();
}

/** One page of the request list. */
export function requests(filter: RequestFilter = {}, signal?: AbortSignal): Promise<RequestPage> {
  const query = requestQuery(filter);
  return get<RequestPage>(`/api/requests${query ? `?${query}` : ""}`, signal);
}

/** One request and its records. Without `span`, the trace id must name one request. */
export function request(key: TraceKey, signal?: AbortSignal): Promise<RequestDetail> {
  return get<RequestDetail>(`/api/request?${requestQuery(key)}`, signal);
}

/** Where the browser downloads the profile `id` names. */
export function profileDownload(id: number): string {
  return under(aimed(`/api/profile?id=${id}`));
}

/** The lines the coverage record `id` names. */
export function coverage(id: number, signal?: AbortSignal): Promise<CoverageMap> {
  return get<CoverageMap>(`/api/coverage?id=${id}`, signal);
}

/** The text of `file`, which the coverage record `id` names. */
export function source(id: number, file: string, signal?: AbortSignal): Promise<SourceFile> {
  return get<SourceFile>(`/api/source?coverage=${id}&file=${encodeURIComponent(file)}`, signal);
}

/** One sign-in to the viewer with its token: when, from which address, and with which browser. */
export interface SignIn {
  at_us: number;
  /** The IP address it came from, or `null` when the service could not read it. */
  address: string | null;
  /** The browser's `User-Agent`, at most 256 bytes, or `null` when it sent none. */
  user_agent: string | null;
}

/** The newest 50 sign-ins to the viewer, the newest first. */
export function signIns(signal?: AbortSignal): Promise<SignIn[]> {
  return get<SignIn[]>("/api/sign-ins", signal);
}

/** Where a replay is sent, or a `null` target when there is nowhere to send one. */
export function replayTarget(signal?: AbortSignal): Promise<ReplayTarget> {
  return get<ReplayTarget>("/api/replay", signal);
}

/** Sends the request `key` names again. `headers` has a value for each redacted header the developer typed. */
export function replay(key: { trace: string; span: string }, headers: Record<string, string>): Promise<Replayed> {
  return send<Replayed>("POST", "/api/replay", { trace: key.trace, span: key.span, headers });
}

/** The text of a test that sends the request `key` names again and checks its recorded response. */
export function toTest(key: { trace: string; span: string }, signal?: AbortSignal): Promise<{ text: string }> {
  return get<{ text: string }>(`/api/to-test?${requestQuery(key)}`, signal);
}

/** The requests and errors of the five minutes before `until` (now when it is not set). */
export function summary(until?: number, signal?: AbortSignal): Promise<Summary> {
  return get<Summary>(`/api/summary${until === undefined ? "" : `?until=${until}`}`, signal);
}

/** Each method and route, with its count, errors and durations. */
export function routes(signal?: AbortSignal): Promise<Routes> {
  return get<Routes>("/api/routes", signal);
}

/** Each query call site, with its count, time and repeats. */
export function statements(signal?: AbortSignal): Promise<Statements> {
  return get<Statements>("/api/statements", signal);
}

/** One kind of outbound call to one peer, of `GET /api/outbound`. */
export interface OutboundPeer {
  /** The event kind: `http`, `mail`, `cache`, `queue`, `ldap`, `imap`, `file_transfer`, `redis`, `transaction`, `migration`, or a kind added later. */
  kind: string;
  /** What the calls reached: a host and port, a mail, LDAP, IMAP or file transfer block, a cache or rate limit store, a queue or a database. */
  peer: string;
  count: number;
  /** How many of the calls threw an error. */
  failed: number;
  total_us: number;
  max_us: number;
  /** When its newest call started. */
  last_us: number;
  /** How many requests and runs made a call to it. */
  requests: number;
  /** The class of the newest error a call to it threw, or `null` when none threw. */
  error: string | null;
}

/** `GET /api/outbound`: the peers of the newest 20,000 outbound calls, at most 200, the most total time first. */
export interface Outbound {
  peers: OutboundPeer[];
  /** Those calls had more than 200 kinds and peers. */
  cut: boolean;
  /** The index has older outbound calls, which are not read. */
  partial: boolean;
}

/** Each kind and peer of the outbound calls, with its count, failures and time. */
export function outbound(signal?: AbortSignal): Promise<Outbound> {
  return get<Outbound>("/api/outbound", signal);
}

/** One copy site and reason over many requests, of `GET /api/copies`. */
export interface CopySiteSum {
  file: string;
  line: number;
  /** The BLAKE3 of the file's text when the program was compiled. */
  hash: string;
  /** Why the compiler kept the copy, as a snake-case name. */
  reason: string;
  /** What the reason means and how to remove the copy, or `null` for a reason this build does not know. */
  help: string | null;
  /** How many times the site copied. */
  copies: number;
  /** The entries or bytes those copies copied. */
  units: number;
  /** How many requests and runs copied there. */
  requests: number;
  /** When its newest copy was recorded. */
  last_us: number;
}

/** `GET /api/copies`: the copy sites of the newest 20,000 copy records, at most 200, the most copies first. */
export interface CopiesSummary {
  sites: CopySiteSum[];
  /** Those records had more than 200 sites. */
  cut: boolean;
  /** The index has older copy records, which are not read. */
  partial: boolean;
}

/** Each copy site over the recorded requests, with its copies and its requests. */
export function copiesSummary(signal?: AbortSignal): Promise<CopiesSummary> {
  return get<CopiesSummary>("/api/copies", signal);
}

/** `GET /api/coverage/summary`: each file's line counts, summed over the newest 200 coverage records. */
export interface CoverageSummary {
  /** File path to line number to the times it ran. A line that did not run is absent. */
  files: Record<string, Record<string, number>>;
  /** File path to the id of the newest coverage record that names it. `GET /api/source` reads the file with it. */
  sources: Record<string, number>;
  /** How many coverage records were read. */
  records: number;
  /** How many of them were too long to keep, so they list no line. */
  elided: number;
  /** The records named more than 500 files. */
  cut: boolean;
  /** The index has older coverage records, which are not read. */
  partial: boolean;
}

/** The line counts of every file, summed over the recorded requests and runs. */
export function coverageSummary(signal?: AbortSignal): Promise<CoverageSummary> {
  return get<CoverageSummary>("/api/coverage/summary", signal);
}

/** How one fire of a scheduled entry went. */
export type FireOutcome = "ran" | "failed" | "not_started";

/** One `[[schedule]]` entry in `GET /api/schedule`. */
export interface ScheduleEntry {
  name: string;
  /** The script it runs. Empty where the entry writes none. */
  script: string;
  cron?: string;
  /** The server event it runs on, such as `failed`. */
  on?: string;
  timezone?: string;
  fleet: boolean;
  /** Whether this server armed the entry. */
  armed: boolean;
  /** Why the entry is not armed, where it is not. */
  reason?: string;
  /** When it runs next, in microseconds since the epoch. */
  next_us?: number;
  /** Its last fire since the server started. */
  last?: { at_us: number; outcome: FireOutcome; message?: string };
}

/** `GET /api/schedule`: the newest schedule snapshot. `at_us` is null before the server wrote one. */
export interface ScheduleSnapshot {
  at_us: number | null;
  entries: ScheduleEntry[];
}

/** One dead-letter job of a queue. */
export interface DeadJob {
  id: number;
  /** The job's script. */
  job: string;
  at_us: number;
  attempts: number;
  /** The first line of its last error. */
  error: string;
}

/** One queue in `GET /api/queues`. */
export interface QueueState {
  name: string;
  pending: number;
  due: number;
  failed: number;
  dead: number;
  /** The newest 20 dead-letter jobs, newest first. */
  dead_jobs: DeadJob[];
}

/** `GET /api/queues`: the newest queue snapshot. `at_us` is null before the server wrote one. */
export interface QueuesSnapshot {
  at_us: number | null;
  connection: string | null;
  queues: QueueState[];
}

/** The scheduler's entries, as the running server wrote them last. */
export function schedule(signal?: AbortSignal): Promise<ScheduleSnapshot> {
  return get<ScheduleSnapshot>("/api/schedule", signal);
}

/** Each queue's counts and dead-letter jobs, as the running server wrote them last. */
export function queues(signal?: AbortSignal): Promise<QueuesSnapshot> {
  return get<QueuesSnapshot>("/api/queues", signal);
}

/** What the recording lost, and whether a request can be replayed. */
export function health(signal?: AbortSignal): Promise<Health> {
  return get<Health>("/api/health", signal);
}

/** `GET path` as JSON, or an `ApiError` with the service's message. */
function get<T>(path: string, signal?: AbortSignal): Promise<T> {
  return answer<T>(path, fetch(under(aimed(path)), signal ? { signal } : {}));
}

/** `method path` with `body` as JSON, or an `ApiError` with the service's message. */
function send<T>(method: "PUT" | "POST" | "DELETE", path: string, body: unknown): Promise<T> {
  const init: RequestInit =
    body === undefined ? { method } : { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) };
  return answer<T>(path, fetch(under(aimed(path)), init));
}

/** Why the chosen server could not be reached, and its name. */
export interface ServerProblem {
  server: string;
  message: string;
}

const [problem, setProblem] = createSignal<ServerProblem | null>(null);

/** The last time the chosen server could not be reached, or `null` once it answers again. */
export const serverProblem = problem;

/** The JSON body of `response`, or an `ApiError` when it is not `200`. A `502` from a remote server
 *  is kept in `serverProblem`, so the frame shows its fix once for every view. */
async function answer<T>(path: string, response: Promise<Response>): Promise<T> {
  const res = await response;
  const body: unknown = await res.json().catch(() => null);
  const remote = aimed(path) !== path || /[?&](remote|group)=/.test(path);
  if (!res.ok) {
    const message = typeof body === "object" && body && "error" in body ? String(body.error) : (refusals(body) ?? res.statusText);
    const name = typeof body === "object" && body && "server" in body ? String(body.server) : server();
    if (res.status === 502 && name) setProblem({ server: name, message });
    throw new ApiError(res.status, message);
  }
  if (remote && problem()) setProblem(null);
  return body as T;
}

/** How often a remote server's view reads its newest watermark, in milliseconds. */
const POLL_MS = 2000;

/**
 * Calls `onBatch` with each watermark `/api/events` pushes, until `signal` aborts. A remote server's
 * events are not passed on, so for one the newest request page is read every `POLL_MS`, and its
 * watermark is passed on when it rose.
 */
export function watermarks(onBatch: (batch: number) => void, signal: AbortSignal): void {
  if (server() !== null) {
    let last = 0;
    const poll = () => {
      if (signal.aborted) return;
      get<{ watermark: number }>("/api/requests?limit=1", signal)
        .then((page) => {
          if (page.watermark > last) {
            last = page.watermark;
            onBatch(last);
          }
        })
        .catch(() => undefined)
        .finally(() => {
          if (!signal.aborted) timer = setTimeout(poll, POLL_MS);
        });
    };
    let timer: ReturnType<typeof setTimeout> = setTimeout(poll, 0);
    signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
    return;
  }
  const source = new EventSource(under("/api/events"));
  source.onmessage = (event) => {
    const batch = Number(event.data);
    if (Number.isInteger(batch)) onBatch(batch);
  };
  signal.addEventListener("abort", () => source.close(), { once: true });
}

/** A trace id and maybe a span id, read from a pasted `traceresponse` value or a bare trace id. */
export interface TraceKey {
  trace: string;
  span?: string;
}

/**
 * Reads `text` as a `traceresponse` (or `traceparent`) value, `00-<trace>-<span>-<flags>`, or as a
 * bare 32-digit trace id. Gives `null` for anything else. Upper-case hex is accepted and lowered.
 */
export function traceKey(text: string): TraceKey | null {
  const value = text.trim().toLowerCase();
  const full = /^[0-9a-f]{2}-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$/.exec(value);
  if (full) return { trace: full[1]!, span: full[2]! };
  if (/^[0-9a-f]{32}$/.test(value)) return { trace: value };
  return null;
}
