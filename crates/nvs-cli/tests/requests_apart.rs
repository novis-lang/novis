//! `rule:concurrency/cross-request-state-is-explicit`: a request gets the same reply whatever runs
//! beside it on its worker.
//!
//! A seed draws two to eight requests to [`PROGRAM`], which has one route for each part that
//! requests share. The built `nvs serve` runs them on one worker. Each route waits on a fetch to
//! the test's own [`Peer`] between its write to the shared part and its read of it, and the peer
//! answers only the fetch the test names. So the test decides which request runs next.
//!
//! **One seed gives one order on every machine.** [`Mix::run`] starts or releases one request, and
//! then waits until that request is at its next fetch or its reply is complete
//! ([`Kind::follows`]). No step waits on time.
//!
//! **The reply alone** is the reply of a new server that serves only that request. A request's
//! token is the only thing in a reply that differs between two requests of one [`Kind`] and
//! variant, so [`alone`] asks for each such pair once, and [`comparable`] writes `<token>` for the
//! token on both sides.
//!
//! **Each request has a token** of its own in its query, a header, its body and its session. Every
//! route prints all four before and after its waits. Another request's token in a reply or in a
//! log record is a leak even where the comparison would not show whose data it is.
//!
//! **A disturber runs beside the others** in the later tests: a request whose client leaves, one
//! that ends at a limit or with an error, a broken one, and an edit of the program. The routes
//! that disturb are in lists of their own ([`LIMITED`], [`THROWN`], [`PARTS`], [`POUR`]), so the
//! seeds of the first two tests draw from [`KINDS`] alone. [`Setup`] is what such a test changes
//! about its server and its client.

mod malformed;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use nvs_test::serve::{POLL, Served};
use parking_lot::Mutex;

/// How long one event may take before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// The seeds `cargo test` runs. Together they draw every route in each of its variants, which
/// [`interleaved_requests_get_the_reply_they_get_alone`] checks.
const SEEDS: std::ops::Range<u64> = 0..24;

/// One worker, so every request shares its thread with the others. The database is in memory and
/// so belongs to one connection: an open transaction never waits for another request's lock, and
/// a row of another request is there only when a connection was shared.
///
/// Each `nvs serve` pins its worker to the first CPU, so the servers of a whole test run share it.
/// The watchdog margin is as long as [`BOUND`], so a worker that waits for CPU time is not
/// reported as stuck. The deadline of a fetch is longer than [`BOUND`], because a fetch waits for
/// the steps of every other request.
const CONFIG: &str = r#"[mode]
default = "production"

[server]
workers = 1
watchdog_margin = "60s"

[log]
target = "file:server.log"
format = "json"

[http.client]
deadline = "10m"

[db.notes]
driver = "sqlite"
path = ":memory:"

[capabilities.db]
connect = ["notes"]

[capabilities.net]
connect = ["127.0.0.1"]
internal = ["127.0.0.1"]
"#;

/// The program, with one route for each shared part. `PEER` is replaced with the [`Peer`]'s
/// address.
const PROGRAM: &str = r##"<?nvs
class Work
{
    public static string $seen = '';
    public static int $count = 0;

    public static function clean(tainted string $text): string
    {
        return Core\Taint::assertTrusted($text, 'the test made this token');
    }

    public static function token(): string
    {
        return Work::clean(Core\Request::queryParameter('token') ?? 'none');
    }

    public static function pause(string $token, string $step): string
    {
        var $answer = Core\Http\Client::get('http://PEER/' . $token . '/' . $step, {
            headers: ['X-Token' => $token],
        });
        return Work::clean($answer->text());
    }

    public static function bodyToken(): string
    {
        string $path = Work::clean(Core\Request::path());
        if ($path == '/json') {
            var $body = Core\Request::json() as array<mixed>;
            return Work::clean($body['token'] as tainted string);
        }
        return Work::clean(Core\Request::formField('token') ?? 'none');
    }

    public static function limit(string $name, string $value): void
    {
        if (!Core\Config::set($name, $value)) {
            throw new RuntimeError($name . ' was not set');
        }
    }

    public static function deeper(int $depth): int
    {
        return Work::deeper($depth + 1) + 1;
    }

    public static function breach(string $path): void
    {
        if ($path == '/limit-memory') {
            Work::limit('limits.memory', '8M');
            string $text = 'xxxxxxxx';
            for (int $i = 0; $i < 40; $i = $i + 1) {
                $text = $text . $text;
            }
            echo Core\Str::length($text);
        }
        if ($path == '/limit-cpu' || $path == '/limit-wall') {
            if ($path == '/limit-cpu') {
                Work::limit('limits.cpu_time', '50ms');
            } else {
                Work::limit('limits.wall_time', '1ms');
            }
            for (int $turn = 0; $turn >= 0; $turn = ($turn + 1) % 1000) {
            }
        }
        if ($path == '/limit-depth') {
            echo Work::deeper(0);
        }
    }

    public static function pauseAndThrow(string $token): string
    {
        string $answer = Work::pause($token, '1');
        if ($answer != '') {
            throw new RuntimeError('this one fails: ' . $token);
        }
        return $answer;
    }

    public static function identity(): string
    {
        return 'query=' . Work::token()
            . ' header=' . Work::clean(Core\Request::header('X-Token') ?? 'none')
            . ' body=' . Work::bodyToken()
            . ' session=' . Work::clean((Core\Session::get('token') ?? 'none') as tainted string)
            . ' seen=' . Work::$seen
            . ' steps=' . (Core\Config::get('max_regex_steps') ?? 'none')
            . "\n";
    }
}

string $path = Work::clean(Core\Request::path());
string $token = Work::token();
string $variant = Work::clean(Core\Request::queryParameter('variant') ?? '0');

if ($path == '/sign-in') {
    Core\Session::setLongLived('token', $token);
    echo 'signed in ', $token, "\n";
    exit;
}

if ($path == '/stream') {
    var $stream = Core\Response::startStream('text/plain');
    $stream->write(Work::identity());
    $stream->write(Work::pause($token, '1') . "\n");
    $stream->write(Work::pause($token, '2') . "\n");
    $stream->write(Work::identity());
    $stream->end();
    exit;
}

// The reply is larger than the sockets keep. The child waits on the peer while it is sent.
if ($path == '/pour') {
    var $pour = Core\Response::startStream('text/plain');
    $pour->write(Work::identity());
    string $block = Core\Str::repeat($token, 4096);
    var $waits = spawn script 'child.nvs' with(arguments: $token, output: 'capture');
    for (int $turn = 0; $turn < 512; $turn = $turn + 1) {
        $pour->write($block);
    }
    var $waited = await $waits;
    $pour->end();
    exit;
}

if ($path == '/json') {
    string $before = Work::identity();
    var $order = Core\Request::json() as array<mixed>;
    Work::pause($token, '1');
    Core\Response::sendJson([
        'before' => $before,
        'order' => $order,
        'after' => Work::identity(),
    ]);
    exit;
}

// `files` reads the body, so it comes before `formField`.
if ($path == '/upload') {
    foreach (Core\Request::files() as Core\Request\Part $part) {
        string $name = Work::clean($part->filename() ?? 'none');
        Work::pause($token, $name);
        echo $name, ' ', Work::clean(Core\Encoding::decodeText($part->readAll(), Core\Charset::Utf8)), "\n";
    }
    echo Work::identity();
    exit;
}

echo Work::identity();

if ($path == '/statics') {
    Work::$seen = $token;
    Work::$count = Work::$count + 1;
    Work::pause($token, '1');
    echo Work::$seen, ' ', Work::$count, "\n";
    Work::$count = Work::$count + 1;
    Work::pause($token, '2');
    echo Work::$seen, ' ', Work::$count, "\n";
}

if ($path == '/session') {
    Core\Session::setShortLived('short', $token);
    Core\Session::setLongLived('long', $token);
    Work::pause($token, '1');
    echo (Core\Session::get('short') ?? 'none') as tainted string, "\n";
    Core\Session::regenerate();
    Work::pause($token, '2');
    echo (Core\Session::get('long') ?? 'none') as tainted string, "\n";
}

if ($path == '/cache') {
    var $cache = Core\Cache::memory();
    echo $cache->get('kept-' . $token) == null ? 'nothing yet' : 'already there', "\n";
    $cache->put('kept-' . $token, $token);
    Work::pause($token, '1');
    echo $cache->get('kept-' . $token) as string, "\n";
    $cache->forget('kept-' . $token);
    Work::pause($token, '2');
    echo $cache->get('kept-' . $token) == null ? 'gone' : 'still there', "\n";
}

if ($path == '/database') {
    var $db = Core\Db::connect('notes');
    $db->execute('create table if not exists notes (id integer primary key, text text not null)', []);
    try {
        $db->runTransaction(fn(Core\Db\Transaction $tx): void => {
            $tx->execute('insert into notes (text) values (?)', [$token]);
            Work::pause($token, '1');
            $tx->execute('insert into notes (text) values (?)', [$token]);
            Work::pause($token, '2');
            foreach ($tx->query('select id, text from notes order by id', []) as Core\Db\Row $row) {
                echo $row->int('id') ?? 0, ' ', $row->string('text') ?? '', "\n";
            }
            $tx->rollBack('the rows are not kept');
        });
    } catch (Core\Db\RolledBack $undone) {
        echo $undone->reason, "\n";
    }
    echo $db->query('select id from notes', [])->count(), " rows\n";
}

if ($path == '/fetch') {
    echo Work::pause($token, '1'), "\n";
    echo Work::pause($token, '2'), "\n";
    echo Work::pause($token, '3'), "\n";
}

if ($path == '/template') {
    Core\Html\Markup $inner = html`<b title="{$token}">{$token} & more</b>`;
    Work::pause($token, '1');
    Core\Html\Markup $outer = html`<p>{$inner} {$token}</p>`;
    Work::pause($token, '2');
    echo $outer, "\n";
}

if ($path == '/regex') {
    var $match = Core\Regex::match('id-' . $token . '-end', "id-(\\w+)-(\\w+)");
    Work::pause($token, '1');
    echo $match?->group(1) ?? 'none', ' ', $match?->group(2) ?? 'none', "\n";
    echo Core\Regex::replace('a ' . $token . ' b', "\\s+", '_'), "\n";
}

if ($path == '/script') {
    Work::$seen = 'parent ' . $token;
    var $child = spawn script 'child.nvs' with(arguments: $token, output: 'capture');
    var $result = await $child;
    echo $result->output;
    Work::pause($token, '2');
}

if ($path == '/group') {
    var $both = Core\Task::all({
        left: fn(): string => {
            string $first = Work::pause($token, 'left-1');
            string $second = Work::pause($token, 'left-2');
            Work::pause($token, 'left-done');
            return $first . ', ' . $second;
        },
        right: fn(): string => {
            string $first = Work::pause($token, 'right-1');
            string $second = Work::pause($token, 'right-2');
            Work::pause($token, 'right-done');
            return $first . ', ' . $second;
        },
    });
    echo $both->left, "\n", $both->right, "\n";
}

if ($path == '/after') {
    Core\Task::runAfterResponse(fn(): void => {
        Core\Log::write(Core\Log::Level::Info, 'late one', ['token' => $token]);
        echo 'late output ', Work::pause($token, 'late'), "\n";
        Core\Log::write(Core\Log::Level::Info, 'late two', ['token' => $token]);
    });
    Core\Task::runAfterResponse(fn(): void => {
        Work::pause($token, 'late-done');
    });
    Work::pause($token, '1');
}

if ($path == '/log') {
    Core\Log::write(Core\Log::Level::Info, 'before the wait', ['token' => $token]);
    Work::pause($token, '1');
    Core\Log::write(Core\Log::Level::Info, 'after the wait', ['token' => $token]);
}

if ($path == '/dates') {
    string $zone = $variant == '0' ? 'Europe/Berlin' : 'America/New_York';
    string $locale = $variant == '0' ? 'en' : 'pl';
    var $instant = Core\Time\DateTime::fromIso('2024-07-05 14:07:09', 'UTC')->toInstant();
    var $there = $instant->in(Core\Time\Zone::of($zone));
    Work::pause($token, '1');
    echo $there->format("EEEE, d MMMM yyyy HH:mm XXX"), ' ', $token, "\n";
    echo Core\Cldr::pluralCategory(3, $locale) == Core\Cldr::PluralCategory::Few ? 'few' : 'not few', "\n";
    Work::pause($token, '2');
    echo $instant->in(Core\Time\Zone::of($zone))->format('yyyy-MM-dd HH:mm XXX'), "\n";
}

if ($path == '/config') {
    string $steps = $variant == '0' ? '5000' : '7000';
    echo Core\Config::set('max_regex_steps', $steps) ? 'set' : 'not set', "\n";
    Work::pause($token, '1');
    echo Core\Config::get('max_regex_steps') ?? 'none', "\n";
    Work::pause($token, '2');
}

// The text is larger than the memory limit that `/limit-memory` sets for itself.
if ($path == '/limits') {
    for (int $round = 0; $round < 3; $round = $round + 1) {
        echo Core\Config::get('limits.memory') ?? 'none', ' ';
        echo Core\Config::get('limits.cpu_time') ?? 'none', ' ';
        echo Core\Config::get('limits.wall_time') ?? 'none', ' ';
        echo Core\Str::length(Core\Str::repeat('x', 12000000)), "\n";
        if ($round < 2) {
            Work::pause($token, $round == 0 ? '1' : '2');
        }
    }
}

// The request has a static, an open transaction and output when it reaches its limit.
if (Core\Str::startsWith($path, '/limit-')) {
    Work::$seen = $token;
    var $limited = Core\Db::connect('notes');
    $limited->execute('create table if not exists notes (id integer primary key, text text not null)', []);
    $limited->runTransaction(fn(Core\Db\Transaction $tx): void => {
        $tx->execute('insert into notes (text) values (?)', [$token]);
        Work::pause($token, '1');
        Work::breach($path);
    });
}

if ($path == '/throw-transaction') {
    Work::$seen = $token;
    var $failing = Core\Db::connect('notes');
    $failing->execute('create table if not exists notes (id integer primary key, text text not null)', []);
    $failing->runTransaction(fn(Core\Db\Transaction $tx): void => {
        $tx->execute('insert into notes (text) values (?)', [$token]);
        Work::pauseAndThrow($token);
    });
}

if ($path == '/throw-template') {
    Core\Html\Markup $page = html`<p>{$token} <?= Work::pauseAndThrow($token) ?></p>`;
    echo $page;
}

if ($path == '/throw-callback') {
    var $made = Core\Arr::map(['a', 'b'], fn(string $name): string => $name . Work::pauseAndThrow($token));
    echo Core\Arr::count($made);
}

if ($path == '/throw-finally') {
    try {
        Work::pauseAndThrow($token);
    } finally {
        Work::pause($token, '2');
        throw new RuntimeError('the finally fails: ' . $token);
    }
}

// `/parts` runs code of the other files for the first time after its first wait.
if ($path == '/parts' || $path == '/parts-now') {
    require 'parts/body.nvs';
    require 'parts/signature.nvs';
    require 'parts/child.nvs';
    var $early = new Child();
    if ($path == '/parts') {
        Work::pause($token, '1');
    }
    echo Body::text($token), "\n", Signature::text($token), "\n";
    echo $early->describe(), "\n", (new Child())->describe(), "\n";
    if ($path == '/parts') {
        Work::pause($token, '2');
        echo Body::text($token), "\n", Signature::text($token), "\n";
        echo $early->describe(), "\n", (new Child())->describe(), "\n";
    }
}

echo Work::identity();
"##;

/// The script `/script` and `/pour` start. It has statics of its own and waits on the peer too.
const CHILD: &str = r#"<?nvs
class Work
{
    public static string $seen = 'nothing';
}

string $token = Core\Taint::assertTrusted((Core\Script::arguments() ?? 'none') as tainted string, 'the test made this token');
echo 'child found ', Work::$seen, "\n";
Work::$seen = $token;
var $answer = Core\Http\Client::get('http://PEER/' . $token . '/1', { headers: ['X-Token' => $token] });
echo 'child ', Work::$seen, ' ', $answer->text(), "\n";
"#;

/// The files `/parts` requires, before any edit.
const PART_FILES: &[(&str, &str)] = &[
    (
        "parts/body.nvs",
        r"<?nvs
class Body
{
    public static function text(string $token): string
    {
        return 'first body ' . $token;
    }
}
",
    ),
    (
        "parts/signature.nvs",
        r"<?nvs
class Signature
{
    public static function text(string $token): string
    {
        return 'first signature ' . $token;
    }
}
",
    ),
    (
        "parts/base.nvs",
        r"<?nvs
class Base
{
    public string $base = 'the base';

    public function name(): string
    {
        return 'first child';
    }

    public function describe(): string
    {
        return $this->name() . ' of ' . $this->base;
    }
}
",
    ),
    (
        "parts/child.nvs",
        r"<?nvs
require 'base.nvs';

class Child extends Base
{
}
",
    ),
];

/// The edits of [`PART_FILES`], in their order: the file, its new text, and what the page prints
/// once the edit is in use. They change a body, a signature, and a class below a base class.
const EDITS: &[(&str, &str, &str)] = &[
    (
        "parts/body.nvs",
        r"<?nvs
class Body
{
    public static function text(string $token): string
    {
        string $what = 'second body ';
        return $what . $token;
    }
}
",
        "second body",
    ),
    (
        "parts/signature.nvs",
        r"<?nvs
class Signature
{
    public static function text(string $token, uint $times = 2, string $mark = 'second signature '): string|int
    {
        return Core\Str::repeat($mark, $times) . $token;
    }
}
",
        "second signature",
    ),
    (
        "parts/child.nvs",
        r"<?nvs
require 'base.nvs';

class Child extends Base
{
    public string $own = 'second child';

    public function name(): string
    {
        return $this->own;
    }
}
",
        "second child",
    ),
];

/// How a request sends its token in its body.
#[derive(Clone, Copy, Debug)]
enum Body {
    Form,
    Json,
    Upload,
}

/// One route of [`PROGRAM`].
#[derive(Debug)]
struct Kind {
    name: &'static str,
    body: Body,
    /// How many forms the route has. A request sends its variant in its query.
    variants: u64,
    /// The fetches that arrive after each fetch is answered. `start` is the request itself. A
    /// fetch with no entry is followed by no other one. When no fetch of a request is open, its
    /// reply follows.
    follows: &'static [(&'static str, &'static [&'static str])],
    /// The records the route writes to the log file, each with the token.
    records: usize,
    /// The status of its reply.
    status: u16,
}

/// A route that waits on the fetches `1` and `2`.
const TWO: &[(&str, &[&str])] = &[("start", &["1"]), ("1", &["2"])];

/// A route that waits on the fetch `1`.
const ONE: &[(&str, &[&str])] = &[("start", &["1"])];

/// A fetch whose reply must be complete before the test goes on, though the request has one more
/// fetch open.
const REPLY: &str = "reply";

const fn kind(
    name: &'static str,
    follows: &'static [(&'static str, &'static [&'static str])],
) -> Kind {
    Kind {
        name,
        body: Body::Form,
        variants: 1,
        follows,
        records: 0,
        status: 200,
    }
}

/// A route whose request fails. Its reply is a `500`.
const fn failing(
    name: &'static str,
    follows: &'static [(&'static str, &'static [&'static str])],
    records: usize,
) -> Kind {
    Kind {
        records,
        status: 500,
        ..kind(name, follows)
    }
}

/// The routes that end at a limit after their wait: the memory limit, the two time limits and the
/// recursion limit.
const LIMITED: &[Kind] = &[
    failing("limit-memory", ONE, 0),
    failing("limit-cpu", ONE, 0),
    failing("limit-wall", ONE, 0),
    failing("limit-depth", ONE, 0),
];

/// What the log says about each route of [`LIMITED`].
const LIMIT_RECORDS: &[&str] = &[
    "exceeded its memory limit",
    "exceeded its CPU-time limit",
    "exceeded its wall-time limit",
    "RecursionError",
];

/// The routes that end with an uncaught error after their wait. The record of the error has the
/// token in its message.
const THROWN: &[Kind] = &[
    failing("throw-transaction", ONE, 1),
    failing("throw-template", ONE, 1),
    failing("throw-callback", ONE, 1),
    failing("throw-finally", TWO, 1),
];

/// The route that prints its own limits, and uses more memory than `/limit-memory` may.
const LIMITS: &Kind = &kind("limits", TWO);

/// The route that runs the code of [`PART_FILES`].
const PARTS: &Kind = &kind("parts", TWO);

/// The route that sends more than its client reads.
const POUR: &Kind = &kind("pour", ONE);

const KINDS: &[Kind] = &[
    kind("statics", TWO),
    kind("session", TWO),
    kind("cache", TWO),
    kind("database", TWO),
    kind("fetch", &[("start", &["1"]), ("1", &["2"]), ("2", &["3"])]),
    kind("template", TWO),
    Kind {
        body: Body::Json,
        ..kind("json", ONE)
    },
    kind("regex", ONE),
    Kind {
        body: Body::Upload,
        ..kind("upload", &[("start", &["a.txt"]), ("a.txt", &["b.txt"])])
    },
    kind("stream", TWO),
    kind("script", TWO),
    // Each task ends with a fetch, so the test knows when the task went on.
    kind(
        "group",
        &[
            ("start", &["left-1", "right-1"]),
            ("left-1", &["left-2"]),
            ("left-2", &["left-done"]),
            ("right-1", &["right-2"]),
            ("right-2", &["right-done"]),
        ],
    ),
    // `late-done` shows that the work after the reply has ended.
    Kind {
        records: 3,
        ..kind(
            "after",
            &[
                ("start", &["1"]),
                ("1", &[REPLY, "late"]),
                ("late", &["late-done"]),
            ],
        )
    },
    Kind {
        records: 2,
        ..kind("log", ONE)
    },
    Kind {
        variants: 2,
        ..kind("dates", TWO)
    },
    Kind {
        variants: 2,
        ..kind("config", TWO)
    },
];

impl Kind {
    /// What arrives after the fetch `step` is answered.
    fn after(&self, step: &str) -> &'static [&'static str] {
        self.follows
            .iter()
            .find(|(from, _)| *from == step)
            .map_or(&[], |(_, then)| then)
    }
}

/// What the peer does with an open fetch.
#[derive(Clone, Copy)]
enum Release {
    Answer,
    /// Sends no answer, and waits until the server closes the fetch's connection.
    AwaitClose,
}

/// What the test waits for.
enum Event {
    /// A request's fetch reached the peer. Sending on `release` ends its wait.
    Fetch {
        token: String,
        step: String,
        release: Sender<Release>,
    },
    /// A request's reply is complete. `connection` is where the next request can be sent.
    Reply {
        token: String,
        reply: String,
        connection: Option<BufReader<TcpStream>>,
    },
    /// The server closed the connection of a fetch that got [`Release::AwaitClose`].
    Closed { token: String },
}

/// The HTTP server every route's fetch goes to. It keeps each connection open for the next
/// fetch, so the worker's pool gives one request's connection to another. It answers a fetch with
/// the token in the fetch's header, once the test releases it.
struct Peer {
    addr: SocketAddr,
}

impl Peer {
    /// Starts the peer, which sends an [`Event::Fetch`] for each fetch. Its thread ends with the
    /// test process.
    fn start(events: Sender<Event>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let addr = listener.local_addr().expect("the bound address");
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let events = events.clone();
                thread::spawn(move || {
                    // An error is a connection the server closed, which ends its thread.
                    let _ = answer_fetches(stream, &events);
                });
            }
        });
        Self { addr }
    }
}

/// Answers each fetch on `stream` once its [`Event::Fetch`] is released.
fn answer_fetches(stream: TcpStream, events: &Sender<Event>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    loop {
        let mut request = String::new();
        if reader.read_line(&mut request)? == 0 {
            return Ok(());
        }
        let mut header = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("x-token")
            {
                value.trim().clone_into(&mut header);
            }
        }
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (token, step) = path
            .trim_start_matches('/')
            .split_once('/')
            .unwrap_or_default();
        let (release, released) = unbounded();
        let sent = events.send(Event::Fetch {
            token: token.to_owned(),
            step: step.to_owned(),
            release,
        });
        // The test is over when either channel is closed.
        if sent.is_err() {
            return Ok(());
        }
        match released.recv() {
            Ok(Release::Answer) => {}
            Ok(Release::AwaitClose) => {
                // A reset ends the connection too.
                if !matches!(reader.read(&mut [0]), Ok(1..)) {
                    let token = token.to_owned();
                    let _ = events.send(Event::Closed { token });
                }
                return Ok(());
            }
            Err(_) => return Ok(()),
        }
        let body = format!("released {header} {step}");
        write!(
            reader.get_mut(),
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )?;
    }
}

/// One drawn request.
#[derive(Clone, Debug)]
struct Drawn {
    kind: &'static Kind,
    variant: u64,
    token: String,
    /// How many of the [`EDITS`] were in use when the request started.
    version: usize,
    /// Whether the request asked for its connection to stay open.
    kept: bool,
}

impl Drawn {
    /// The request's bytes, with `cookie` as its session.
    fn bytes(&self, cookie: &str) -> Vec<u8> {
        let token = &self.token;
        let (media, body) = match self.kind.body {
            Body::Form => (
                "application/x-www-form-urlencoded",
                format!("token={token}"),
            ),
            Body::Json => (
                "application/json",
                format!(r#"{{"token": "{token}", "lines": [1, 2, {{"of": "{token}"}}]}}"#),
            ),
            Body::Upload => {
                let file = |name: &str| {
                    format!(
                        "--b\r\ncontent-disposition: form-data; name=\"file\"; \
                         filename=\"{name}\"\r\ncontent-type: text/plain\r\n\r\n{name} of {token}\r\n"
                    )
                };
                (
                    "multipart/form-data; boundary=b",
                    format!(
                        "--b\r\ncontent-disposition: form-data; name=\"token\"\r\n\r\n{token}\r\n\
                         {}{}--b--\r\n",
                        file("a.txt"),
                        file("b.txt")
                    ),
                )
            }
        };
        let connection = if self.kept { "keep-alive" } else { "close" };
        let headers = format!("Connection: {connection}\r\n{cookie}");
        self.head(&format!("/{}", self.kind.name), &headers, media, &body)
    }

    fn head(&self, path: &str, headers: &str, media: &str, body: &str) -> Vec<u8> {
        let Self { variant, token, .. } = self;
        format!(
            "POST {path}?token={token}&variant={variant} HTTP/1.1\r\nHost: example.com\r\n\
             X-Token: {token}\r\n{headers}Content-Type: {media}\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }
}

/// Sends `request` on a new connection and returns the whole reply.
fn exchange(addr: SocketAddr, request: &[u8]) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(BOUND))?;
    stream.write_all(request)?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    Ok(String::from_utf8_lossy(&reply).into_owned())
}

/// Opens a connection whose reads end with an error after [`BOUND`].
fn connect(addr: SocketAddr) -> std::io::Result<BufReader<TcpStream>> {
    let stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(BOUND))?;
    Ok(BufReader::new(stream))
}

/// Reads one reply from `connection`, to the end its own headers give it. The bytes after it stay
/// in the connection.
fn framed(connection: &mut BufReader<TcpStream>) -> std::io::Result<String> {
    let mut reply = Vec::new();
    let line = |reply: &mut Vec<u8>, connection: &mut BufReader<TcpStream>| {
        let from = reply.len();
        connection.read_until(b'\n', reply)?;
        if reply.ends_with(b"\r\n") {
            Ok(String::from_utf8_lossy(&reply[from..])
                .trim_end()
                .to_ascii_lowercase())
        } else {
            let text = String::from_utf8_lossy(reply).into_owned();
            Err(std::io::Error::other(format!("the reply ends in {text:?}")))
        }
    };
    let part = |length: usize, reply: &mut Vec<u8>, connection: &mut BufReader<TcpStream>| {
        let from = reply.len();
        reply.resize(from + length, 0);
        connection.read_exact(&mut reply[from..])
    };
    let mut length = 0;
    let mut chunked = false;
    loop {
        let header = line(&mut reply, connection)?;
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("content-length:") {
            length = value.trim().parse().map_err(std::io::Error::other)?;
        }
        chunked |= header.starts_with("transfer-encoding:") && header.ends_with("chunked");
    }
    if !chunked {
        part(length, &mut reply, connection)?;
    }
    while chunked {
        let size = line(&mut reply, connection)?;
        let size = usize::from_str_radix(&size, 16).map_err(std::io::Error::other)?;
        part(size + 2, &mut reply, connection)?;
        chunked = size > 0;
    }
    Ok(String::from_utf8_lossy(&reply).into_owned())
}

/// The generator SplitMix64, whose output depends on the seed alone.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `bound`.
    fn below(&mut self, bound: usize) -> usize {
        let bound = u64::try_from(bound).expect("a length fits");
        usize::try_from(self.next() % bound).expect("a number below a length fits")
    }

    fn request(&mut self) -> Drawn {
        let kind = &KINDS[self.below(KINDS.len())];
        self.request_of(kind)
    }

    fn request_of(&mut self, kind: &'static Kind) -> Drawn {
        Drawn {
            kind,
            variant: self.next() % kind.variants,
            token: format!("{:016x}", self.next()),
            version: 0,
            kept: false,
        }
    }
}

/// What one run gave: each request with its reply, the order they ran in, and the log file.
struct Ran {
    replies: Vec<(Drawn, String)>,
    /// The requests whose client left.
    left: Vec<Drawn>,
    /// The kinds of the disturbers that ended while an undisturbed request waited.
    ended_beside: BTreeSet<&'static str>,
    order: String,
    log: String,
}

/// What a test changes about its server and its client.
#[derive(Clone, Copy, Default)]
struct Setup {
    /// Added to [`CONFIG`].
    config: &'static str,
    /// Whether a request is sent on the connection of one that has its reply.
    keep: bool,
    /// How many of the [`EDITS`] the program starts with.
    edits: usize,
}

/// A server, its peer, and the requests that run on it.
struct Mix {
    served: Served,
    setup: Setup,
    events: Receiver<Event>,
    sent: Sender<Event>,
    requests: Vec<Drawn>,
    /// The open fetches: the request, the fetch's name, and what ends its wait.
    open: Vec<(usize, String, Sender<Release>)>,
    replies: BTreeMap<usize, String>,
    /// The requests whose client leaves during one of their waits.
    leaves: BTreeSet<usize>,
    /// The open connections of the requests in `leaves`.
    clients: BTreeMap<usize, BufReader<TcpStream>>,
    /// The requests whose client left and that the server stopped.
    cancelled: BTreeSet<usize>,
    /// The request sent right behind another one, on the same connection.
    behind: BTreeMap<usize, usize>,
    /// The connections with no request, in the order they became free.
    idle: Vec<BufReader<TcpStream>>,
    /// How many requests were sent on a connection that had one before.
    reused: usize,
    /// How many of the [`EDITS`] are in use.
    edits: usize,
    /// See [`Ran::ended_beside`].
    ended_beside: BTreeSet<&'static str>,
    order: String,
    _data: nvs_repo::Scratch,
}

impl Mix {
    /// Starts a new server for `requests`.
    fn start(setup: Setup, requests: Vec<Drawn>) -> Self {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let (sent, events) = unbounded();
        let peer = Peer::start(sent.clone());
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "requests-apart-{}-{}",
            std::process::id(),
            STARTED.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("parts")).expect("the case's directory is created");
        let peer = peer.addr.to_string();
        for (name, text) in [
            ("app.nvs", PROGRAM.replace("PEER", &peer)),
            ("child.nvs", CHILD.replace("PEER", &peer)),
            ("nvs.toml", format!("{CONFIG}{}", setup.config)),
        ] {
            std::fs::write(dir.join(name), text).expect("the case's file is written");
        }
        let edited = EDITS[..setup.edits]
            .iter()
            .map(|(name, text, _)| (name, text));
        for (name, text) in PART_FILES
            .iter()
            .map(|(name, text)| (name, text))
            .chain(edited)
        {
            std::fs::write(dir.join(name), text).expect("the case's file is written");
        }
        let data = nvs_repo::scratch_private("nvsdata");
        let served = Served::spawn(
            Command::new(env!("CARGO_BIN_EXE_nvs"))
                .arg("--data")
                .arg(&*data)
                .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
                .current_dir(&dir)
                .env_remove("NOTIFY_SOCKET"),
            dir,
        );
        Self {
            served,
            setup,
            events,
            sent,
            requests,
            open: Vec::new(),
            replies: BTreeMap::new(),
            leaves: BTreeSet::new(),
            clients: BTreeMap::new(),
            cancelled: BTreeSet::new(),
            behind: BTreeMap::new(),
            idle: Vec::new(),
            reused: 0,
            edits: setup.edits,
            ended_beside: BTreeSet::new(),
            order: String::new(),
            _data: data,
        }
    }

    /// Signs each request's user in, one after another, and returns the `Cookie` header each
    /// request sends.
    fn sign_in(&self) -> Vec<String> {
        self.requests
            .iter()
            .map(|request| {
                let form = "application/x-www-form-urlencoded";
                let bytes = request.head("/sign-in", "Connection: close\r\n", form, "");
                let reply = exchange(self.served.addr, &bytes)
                    .unwrap_or_else(|error| self.fail(&format!("no sign-in reply: {error}")));
                let pairs: Vec<&str> = reply
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
                    .filter_map(|(_, value)| value.trim().split(';').next())
                    .collect();
                if pairs.is_empty() {
                    self.fail(&format!("the sign-in sent no cookie: {reply}"));
                }
                format!("Cookie: {}\r\n", pairs.join("; "))
            })
            .collect()
    }

    /// Runs every request to its end. `draw` picks what goes on next: a request that has not
    /// started, or an open fetch.
    fn run(self, draw: &mut Draw) -> Ran {
        self.run_with(draw, &mut |_| {})
    }

    /// [`Mix::run`], which calls `between` before each step.
    fn run_with(mut self, draw: &mut Draw, between: &mut dyn FnMut(&mut Self)) -> Ran {
        let cookies = self.sign_in();
        let mut waiting: Vec<usize> = (0..self.requests.len())
            .filter(|index| !self.behind.values().any(|second| second == index))
            .collect();
        while !(waiting.is_empty() && self.open.is_empty()) {
            between(&mut self);
            let next = draw.below(waiting.len() + self.open.len());
            let (index, step) = if next < waiting.len() {
                let index = waiting.remove(next);
                self.begin(index, &cookies);
                (index, "start".to_owned())
            } else {
                let (index, step, release) = self.open.remove(next - waiting.len());
                // Its last wait before its reply is the last time its client can leave.
                if self.clients.contains_key(&index) {
                    let then = self.requests[index].kind.after(&step);
                    if then.is_empty() || then.contains(&REPLY) || draw.below(2) == 0 {
                        let _ = write!(self.order, " leave#{index}:{step}");
                        self.note_end(index);
                        self.leave(index, &step, release);
                        continue;
                    }
                }
                let kind = self.requests[index].kind;
                if kind.status != 200 && kind.after(&step).is_empty() {
                    self.note_end(index);
                }
                release
                    .send(Release::Answer)
                    .expect("the peer waits for its release");
                (index, step)
            };
            let kind = self.requests[index].kind;
            let _ = write!(self.order, " {}#{index}:{step}", kind.name);
            let then = kind.after(&step);
            match self.behind.get(&index) {
                // The second request of a connection starts once the first has its reply.
                Some(second) if then.is_empty() => {
                    let second = *second;
                    let first = self.requests[second].kind.after("start");
                    self.settle(&[(index, then), (second, first)]);
                }
                _ => self.settle(&[(index, then)]),
            }
        }
        self.finish()
    }

    /// Notes the end of the disturber `index` when an undisturbed request waits.
    fn note_end(&mut self, index: usize) {
        let waits = self.open.iter().any(|(other, ..)| {
            self.requests[*other].kind.status == 200 && !self.leaves.contains(other)
        });
        if waits {
            self.ended_beside.insert(self.requests[index].kind.name);
        }
    }

    /// Sends the request `index`, and the one behind it on its connection.
    fn begin(&mut self, index: usize, cookies: &[String]) {
        let second = self.behind.get(&index).copied();
        for index in [Some(index), second].into_iter().flatten() {
            self.requests[index].version = self.edits;
        }
        let keep = self.setup.keep || second.is_some();
        self.requests[index].kept = keep;
        let request = &self.requests[index];
        let (addr, sent, token) = (self.served.addr, self.sent.clone(), request.token.clone());
        let mut bytes = request.bytes(&cookies[index]);
        if self.leaves.contains(&index) {
            let client = connect(addr).and_then(|mut client| {
                client.get_mut().write_all(&bytes)?;
                Ok(client)
            });
            match client {
                Ok(client) => self.clients.insert(index, client),
                Err(error) => self.fail(&format!("request {index} was not sent: {error}")),
            };
            return;
        }
        if !keep {
            thread::spawn(move || {
                let reply = exchange(addr, &bytes)
                    .unwrap_or_else(|error| format!("the reply was cut off: {error}"));
                let _ = sent.send(Event::Reply {
                    token,
                    reply,
                    connection: None,
                });
            });
            return;
        }
        let second = second.map(|second| {
            let request = &self.requests[second];
            bytes.extend(request.bytes(&cookies[second]));
            request.token.clone()
        });
        let used = (!self.idle.is_empty()).then(|| self.idle.remove(0));
        self.reused += usize::from(used.is_some());
        thread::spawn(move || {
            let mut connection = None;
            let reply = used
                .map_or_else(|| connect(addr), Ok)
                .and_then(|mut open| {
                    open.get_mut().write_all(&bytes)?;
                    let reply = framed(&mut open)?;
                    connection = Some(open);
                    Ok(reply)
                })
                .unwrap_or_else(|error| format!("the reply was cut off: {error}"));
            let Some(second) = second else {
                let _ = sent.send(Event::Reply {
                    token,
                    reply,
                    connection,
                });
                return;
            };
            let _ = sent.send(Event::Reply {
                token,
                reply,
                connection: None,
            });
            let mut rest = Vec::new();
            let read = connection.map(|mut open| open.read_to_end(&mut rest));
            let mut reply = String::from_utf8_lossy(&rest).into_owned();
            if !matches!(read, Some(Ok(_))) {
                let _ = write!(reply, "the reply was cut off: {read:?}");
            }
            let _ = sent.send(Event::Reply {
                token: second,
                reply,
                connection: None,
            });
        });
    }

    /// Closes the connection of the request `index`, which waits at the fetch `step`. A streamed
    /// reply has begun by then.
    ///
    /// Where the server stops such a request, this waits until each of its open fetches is closed.
    /// Otherwise the request goes on without its client, so this answers the fetch.
    fn leave(&mut self, index: usize, step: &str, release: Sender<Release>) {
        let mut client = self.clients.remove(&index).expect("the client is there");
        let read = match self.requests[index].kind.name {
            "stream" => 1,
            // The reply is larger than the sockets keep, so the server is still sending it.
            "pour" => 100_000,
            _ => 0,
        };
        if let Err(error) = client.read_exact(&mut vec![0; read]) {
            self.fail(&format!("request {index} sent no {read} bytes: {error}"));
        }
        drop(client);
        if !self.setup.config.contains("cancel_on_disconnect") {
            release
                .send(Release::Answer)
                .expect("the peer waits for its release");
            self.settle(&[(index, self.requests[index].kind.after(step))]);
            return;
        }
        self.cancelled.insert(index);
        let mut releases = vec![release];
        self.open.retain(|(owner, _, release)| {
            if *owner == index {
                releases.push(release.clone());
            }
            *owner != index
        });
        for release in &releases {
            release
                .send(Release::AwaitClose)
                .expect("the peer waits for its release");
        }
        for _ in &releases {
            match self.events.recv_timeout(BOUND) {
                Ok(Event::Closed { token }) if token == self.requests[index].token => {}
                Ok(
                    Event::Closed { token }
                    | Event::Fetch { token, .. }
                    | Event::Reply { token, .. },
                ) => self.fail(&format!(
                    "the client of request {index} left, and a request with the token {token} \
                     went on"
                )),
                Err(_) => self.fail(&format!(
                    "the client of request {index} left, and the request did not end within \
                     {BOUND:?}"
                )),
            }
        }
    }

    /// Whether the request `index` has its reply before the next step, given the fetches it goes
    /// to first.
    fn replies(&self, index: usize, then: &[&str], fetches: &BTreeSet<(usize, &str)>) -> bool {
        let gone = self.leaves.contains(&index) && !self.clients.contains_key(&index);
        let last = !fetches.iter().any(|(owner, _)| *owner == index)
            && !self.open.iter().any(|(owner, ..)| *owner == index);
        !gone && (last || then.contains(&REPLY))
    }

    /// Waits until each request of `running` is at every fetch named beside it, and until its
    /// reply is complete when none of its fetches is open or [`REPLY`] is named.
    fn settle(&mut self, running: &[(usize, &[&str])]) {
        let mut fetches: BTreeSet<(usize, &str)> = running
            .iter()
            .flat_map(|(index, then)| then.iter().map(|step| (*index, *step)))
            .filter(|(_, step)| *step != REPLY)
            .collect();
        loop {
            let settled = running.iter().all(|(index, then)| {
                !self.replies(*index, then, &fetches) || self.replies.contains_key(index)
            });
            if fetches.is_empty() && settled {
                return;
            }
            let names: Vec<usize> = running.iter().map(|(index, _)| *index).collect();
            let Ok(event) = self.events.recv_timeout(BOUND) else {
                self.fail(&format!(
                    "request {names:?} did not reach {fetches:?} or its reply within {BOUND:?}"
                ));
            };
            let token = match &event {
                Event::Fetch { token, .. }
                | Event::Reply { token, .. }
                | Event::Closed { token } => token,
            };
            let Some((index, then)) = running
                .iter()
                .copied()
                .find(|(index, _)| self.requests[*index].token == *token)
            else {
                let other = self
                    .requests
                    .iter()
                    .position(|request| request.token == *token);
                let did = match &event {
                    Event::Fetch { step, .. } => format!("fetched {step:?}"),
                    Event::Reply { reply, .. } => format!("got its reply: {reply}"),
                    Event::Closed { .. } => "had a fetch closed".to_owned(),
                };
                self.fail(&format!(
                    "request {names:?} was the only one to run, and request {other:?} {did}"
                ));
            };
            match event {
                Event::Closed { .. } => {
                    self.fail(&format!("a fetch of request {index} was closed"));
                }
                Event::Fetch { step, release, .. } => {
                    let before = fetches.len();
                    fetches.retain(|(owner, name)| (*owner, *name) != (index, step.as_str()));
                    if fetches.len() == before {
                        self.fail(&format!(
                            "request {index} fetched {step:?} out of its order"
                        ));
                    }
                    self.open.push((index, step, release));
                    // Two tasks reach the peer in either order, and the draw needs one order.
                    self.open.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
                }
                Event::Reply {
                    reply, connection, ..
                } => {
                    if !self.replies(index, then, &fetches) {
                        self.fail(&format!(
                            "request {index} ended before {fetches:?}: {reply}"
                        ));
                    }
                    self.replies.insert(index, reply);
                    self.idle.extend(connection);
                }
            }
        }
    }

    /// Makes the next of the [`EDITS`], and waits until a new request gets it. Each file changes
    /// in one step, so the server never reads half of one.
    fn edit(&mut self) {
        let (name, text, shows) = EDITS[self.edits];
        let path = self.served.dir.join(name);
        let new = path.with_extension("new");
        std::fs::write(&new, text).expect("the edit is written");
        std::fs::rename(&new, &path).expect("the edit is in its place");
        self.edits += 1;
        let _ = write!(self.order, " edit:{}", self.edits);
        let request = Draw(0).request_of(PARTS);
        let form = "application/x-www-form-urlencoded";
        let bytes = request.head("/parts-now", "Connection: close\r\n", form, "");
        let start = Instant::now();
        loop {
            let reply = exchange(self.served.addr, &bytes)
                .unwrap_or_else(|error| self.fail(&format!("no reply after an edit: {error}")));
            if reply.contains(shows) {
                return;
            }
            if start.elapsed() > BOUND {
                self.fail(&format!("no new request got the edit {shows:?}: {reply}"));
            }
            thread::sleep(POLL);
        }
    }

    /// Reads the log file once it has every record the requests write, and gives up the server.
    fn finish(self) -> Ran {
        // Nobody knows how many records a cancelled request wrote before its end.
        let writers: Vec<&Drawn> = self
            .requests
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.cancelled.contains(index))
            .map(|(_, request)| request)
            .collect();
        let records: usize = writers.iter().map(|request| request.kind.records).sum();
        let path = self.served.dir.join("server.log");
        let start = Instant::now();
        let log = loop {
            let log = std::fs::read_to_string(&path).unwrap_or_default();
            let written = log
                .split_inclusive('\n')
                .filter(|line| line.ends_with('\n'))
                .filter(|line| writers.iter().any(|r| line.contains(&r.token)))
                .count();
            if written >= records {
                break log;
            }
            if start.elapsed() > BOUND {
                self.fail(&format!("the log has fewer than {records} records: {log}"));
            }
            thread::sleep(POLL);
        };
        let Self {
            requests,
            mut replies,
            leaves,
            ended_beside,
            order,
            ..
        } = self;
        let mut ran = Ran {
            replies: Vec::new(),
            left: Vec::new(),
            ended_beside,
            order,
            log,
        };
        for (index, request) in requests.into_iter().enumerate() {
            if leaves.contains(&index) {
                ran.left.push(request);
            } else {
                let reply = replies.remove(&index).expect("every request has its reply");
                ran.replies.push((request, reply));
            }
        }
        ran
    }

    fn fail(&self, what: &str) -> ! {
        panic!(
            "{what}\norder:{}\nreplies: {:#?}\nlog: {}\nstderr: {}",
            self.order,
            self.replies,
            std::fs::read_to_string(self.served.dir.join("server.log")).unwrap_or_default(),
            self.served.said()
        );
    }
}

/// The mix that `seed` draws, run to its end on a new server.
fn interleaved(seed: u64) -> Ran {
    let mut draw = Draw(seed);
    let count = 2 + draw.below(7);
    let requests = (0..count).map(|_| draw.request()).collect();
    Mix::start(Setup::default(), requests).run(&mut draw)
}

/// The seconds a session with a long-lived value lasts, which is the default.
const SESSION_LIFE: u64 = 15_552_000;

/// `reply` without what differs between two servers or two requests of one kind:
///
/// - the token, because the reply alone is asked for with another one;
/// - `Date`, because it is the time of the reply;
/// - the trace id, because it is random for each request;
/// - the session's identifier, because it is random for each session;
/// - the seconds the session has left, because they count from the sign-in. A value that is not
///   within an hour of [`SESSION_LIFE`] stays.
fn comparable(request: &Drawn, reply: &str) -> String {
    reply
        .replace(&request.token, "<token>")
        .split_inclusive('\n')
        .map(|line| {
            let Some((name, value)) = line.split_once(':') else {
                return line.to_owned();
            };
            match name.to_ascii_lowercase().as_str() {
                "date" => "date: <date>\r\n".to_owned(),
                "traceresponse" => format!("{name}: <trace>\r\n"),
                "set-cookie" => match value.trim().split_once('=') {
                    Some((cookie, rest)) => {
                        let attributes: Vec<&str> = rest
                            .trim_end()
                            .split(';')
                            .skip(1)
                            .map(|attribute| {
                                let left = attribute
                                    .strip_prefix(" Max-Age=")
                                    .and_then(|left| left.parse().ok());
                                match left {
                                    Some(left)
                                        if (SESSION_LIFE - 3600..=SESSION_LIFE).contains(&left) =>
                                    {
                                        " Max-Age=<left>"
                                    }
                                    _ => attribute,
                                }
                            })
                            .collect();
                        format!("{name}: {cookie}=<session>;{}\r\n", attributes.join(";"))
                    }
                    None => line.to_owned(),
                },
                _ => line.to_owned(),
            }
        })
        .collect()
}

/// The reply of a new server to one request alone. The tests of this file share the server's reply
/// for each kind, variant and version, so each is asked for once.
///
/// Only the routes of [`PARTS`] run code that an edit changes, so every other route has one
/// version.
fn alone(request: &Drawn) -> String {
    type Replies = BTreeMap<(&'static str, u64, usize), Arc<OnceLock<String>>>;
    static REPLIES: Mutex<Replies> = Mutex::new(BTreeMap::new());
    let edits = if request.kind.name == PARTS.name {
        request.version
    } else {
        0
    };
    let key = (request.kind.name, request.variant, edits);
    let reply = Arc::clone(REPLIES.lock().entry(key).or_default());
    let reply = reply.get_or_init(|| {
        let setup = Setup {
            edits,
            ..Setup::default()
        };
        let ran = Mix::start(setup, vec![request.clone()]).run(&mut Draw(0));
        let (request, reply) = &ran.replies[0];
        let status = request.kind.status;
        assert!(
            reply.starts_with(&format!("HTTP/1.1 {status} ")),
            "a {} request alone did not get a {status}: {reply}",
            request.kind.name
        );
        comparable(request, reply)
    });
    // The server repeats a client's `Connection: close`, and that is all a kept connection changes.
    if request.kept {
        reply.replacen("connection: close\r\n", "", 1)
    } else {
        reply.clone()
    }
}

/// Adds to `changed` each reply of `ran` that is not the reply alone.
fn compare(seed: u64, ran: &Ran, changed: &mut String) {
    for (index, (request, reply)) in ran.replies.iter().enumerate() {
        let expected = alone(request);
        let got = comparable(request, reply);
        if got != expected {
            let _ = writeln!(
                changed,
                "seed {seed}, request {index} ({}), order:{}\n--- alone\n{expected}\n--- \
                 interleaved\n{got}",
                request.kind.name, ran.order
            );
        }
    }
}

#[test]
fn interleaved_requests_get_the_reply_they_get_alone() {
    let mut drawn = BTreeSet::new();
    let mut changed = String::new();
    for seed in SEEDS {
        let ran = interleaved(seed);
        compare(seed, &ran, &mut changed);
        drawn.extend(ran.replies.iter().map(|(r, _)| (r.kind.name, r.variant)));
    }
    assert!(changed.is_empty(), "{changed}");
    for kind in KINDS {
        for variant in 0..kind.variants {
            assert!(
                drawn.contains(&(kind.name, variant)),
                "no seed of {SEEDS:?} draws the variant {variant} of {}",
                kind.name
            );
        }
    }
}

/// Checks that no reply and no log record of `ran` has the token of another request, that each
/// `200` has its own, and that each request with a reply wrote its records.
fn assert_apart(seed: u64, ran: &Ran) {
    let tokens: Vec<&str> = ran
        .replies
        .iter()
        .map(|(request, _)| request)
        .chain(&ran.left)
        .map(|request| request.token.as_str())
        .collect();
    for (index, (request, reply)) in ran.replies.iter().enumerate() {
        assert!(
            request.kind.status != 200 || reply.contains(&request.token),
            "seed {seed}, request {index} ({}) has not its own token: {reply}",
            request.kind.name
        );
        for other in tokens.iter().filter(|token| **token != request.token) {
            assert!(
                !reply.contains(other),
                "seed {seed}, request {index} ({}) has the token {other} of another request, \
                 order:{}\n{reply}",
                request.kind.name,
                ran.order
            );
        }
    }
    let mut records: BTreeMap<&str, usize> = BTreeMap::new();
    for line in ran.log.lines() {
        let named: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|token| line.contains(token))
            .collect();
        assert!(
            named.len() <= 1,
            "seed {seed}: one log record has the tokens {named:?}, order:{}\n{line}",
            ran.order
        );
        if let [token] = named[..] {
            *records.entry(token).or_default() += 1;
        }
    }
    for (request, _) in &ran.replies {
        assert_eq!(
            records.get(request.token.as_str()).copied().unwrap_or(0),
            request.kind.records,
            "seed {seed}: the log records of a {} request with the token {}:\n{}",
            request.kind.name,
            request.token,
            ran.log
        );
    }
}

#[test]
fn no_reply_has_another_requests_token() {
    for seed in SEEDS {
        assert_apart(seed, &interleaved(seed));
    }
}

/// Checks that each kind of `kinds` ended beside a waiting request in one of the runs.
fn assert_beside(ended: &BTreeSet<&str>, kinds: &[Kind]) {
    for kind in kinds {
        assert!(
            ended.contains(kind.name),
            "no seed ends a {} request while an undisturbed one waits",
            kind.name
        );
    }
}

/// Runs one request of each kind of `disturbers` beside four drawn ones and one of [`LIMITS`].
fn disturbed(seed: u64, disturbers: &'static [Kind]) -> Ran {
    let mut draw = Draw(seed);
    let mut requests: Vec<Drawn> = (0..4).map(|_| draw.request()).collect();
    requests.push(draw.request_of(LIMITS));
    requests.extend(disturbers.iter().map(|kind| draw.request_of(kind)));
    Mix::start(Setup::default(), requests).run(&mut draw)
}

/// Runs [`disturbed`] for each seed, and checks every reply. Returns the log files.
fn beside(disturbers: &'static [Kind], seeds: std::ops::Range<u64>) -> Vec<String> {
    let mut changed = String::new();
    let mut logs = Vec::new();
    let mut ended = BTreeSet::new();
    for seed in seeds {
        let ran = disturbed(seed, disturbers);
        assert_apart(seed, &ran);
        compare(seed, &ran, &mut changed);
        ended.extend(ran.ended_beside);
        logs.push(ran.log);
    }
    assert!(changed.is_empty(), "{changed}");
    assert_beside(&ended, disturbers);
    logs
}

/// The configuration of a server that stops a request whose client left.
const STOPS: &str = "\n[limits]\ncancel_on_disconnect = [\"POST\"]\n";

/// The configuration of a server that runs such a request on to its end.
const RUNS_ON: &str = "\n[limits]\ndisconnect_grace = \"10m\"\n";

/// The route `name` of [`KINDS`].
fn route(name: &str) -> &'static Kind {
    KINDS
        .iter()
        .find(|kind| kind.name == name)
        .expect("KINDS has the route")
}

/// Runs four drawn requests beside four to six whose clients leave. `config` is [`STOPS`] or
/// [`RUNS_ON`]. A stopped `/script` waits for its child, and must not go on once the child ended.
fn cancelled(seed: u64, config: &'static str) -> Ran {
    let setup = Setup {
        config,
        ..Setup::default()
    };
    let mut draw = Draw(seed);
    let mut requests: Vec<Drawn> = (0..7).map(|_| draw.request()).collect();
    requests.push(draw.request_of(route("stream")));
    if config == STOPS {
        requests.push(draw.request_of(POUR));
        requests.push(draw.request_of(route("script")));
    }
    let leaves = (4..requests.len()).collect();
    let mut mix = Mix::start(setup, requests);
    mix.leaves = leaves;
    mix.run(&mut draw)
}

/// The client leaves while its request waits on a fetch, and while its reply is sent. A server
/// that lists the method in `cancel_on_disconnect` stops the request, and the peer sees its fetch
/// closed. Without the list the request runs on to its end.
#[test]
fn a_cancelled_request_changes_no_other_reply() {
    for (config, seeds) in [(STOPS, 0..5), (RUNS_ON, 5..8)] {
        let mut changed = String::new();
        let mut ended = BTreeSet::new();
        for seed in seeds {
            let ran = cancelled(seed, config);
            assert_apart(seed, &ran);
            compare(seed, &ran, &mut changed);
            ended.extend(ran.ended_beside);
        }
        assert!(changed.is_empty(), "{changed}");
        assert_beside(&ended, std::slice::from_ref(route("stream")));
        if config == STOPS {
            assert_beside(&ended, std::slice::from_ref(POUR));
            assert_beside(&ended, std::slice::from_ref(route("script")));
        }
    }
}

/// Each limited request has an open transaction when it reaches its limit.
#[test]
fn a_limited_request_changes_no_other_reply() {
    for log in beside(LIMITED, 0..4) {
        for record in LIMIT_RECORDS {
            assert!(log.contains(record), "no request {record:?}: {log}");
        }
    }
}

#[test]
fn a_thrown_error_changes_no_other_reply() {
    beside(THROWN, 0..4);
}

/// Runs eight requests of [`PARTS`] beside three drawn ones, and makes the [`EDITS`] while they
/// wait.
fn reloaded(seed: u64) -> Ran {
    let setup = Setup {
        config: "\n[opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"100ms\"\nsettle = \"0s\"\n",
        ..Setup::default()
    };
    let mut draw = Draw(seed);
    let mut requests: Vec<Drawn> = (0..3).map(|_| draw.request()).collect();
    requests.extend((0..8).map(|_| draw.request_of(PARTS)));
    Mix::start(setup, requests).run_with(&mut draw, &mut |mix| {
        // An edit needs a request that started since the last one and still waits.
        let running = mix.open.iter().any(|(index, ..)| {
            let request = &mix.requests[*index];
            request.kind.name == PARTS.name && request.version == mix.edits
        });
        if running && mix.edits < EDITS.len() {
            mix.edit();
        }
    })
}

/// The program changes on disk while requests wait. Each request gets the reply of a server that
/// has only the code of the request's start.
#[test]
fn a_reload_changes_no_running_request() {
    let mut changed = String::new();
    for seed in 0..3 {
        let ran = reloaded(seed);
        let versions: BTreeSet<usize> = ran
            .replies
            .iter()
            .filter(|(request, _)| request.kind.name == PARTS.name)
            .map(|(request, _)| request.version)
            .collect();
        assert_eq!(
            versions,
            (0..=EDITS.len()).collect(),
            "seed {seed}: the versions requests started with, order:{}",
            ran.order
        );
        assert_apart(seed, &ran);
        compare(seed, &ran, &mut changed);
    }
    assert!(changed.is_empty(), "{changed}");
}

/// The broken requests, sent in turn on a new connection and on one that had a whole request
/// before.
struct Broken {
    kinds: Vec<malformed::Kind>,
    /// The number of the last one on a new connection, which picks its kind.
    fresh: usize,
    /// The number of the last one on a used connection, which picks its kind.
    used: usize,
    /// The most whole requests of one mix that were sent on a used connection.
    reused: usize,
}

impl Broken {
    /// Both turns start behind the kind `turn`.
    fn from(turn: usize) -> Self {
        Self {
            kinds: malformed::kinds("/json"),
            fresh: turn,
            used: turn,
            reused: 0,
        }
    }

    /// Runs eight drawn requests, which share connections, and a broken one before each step.
    fn mix(&mut self, seed: u64) -> Ran {
        let setup = Setup {
            keep: true,
            ..Setup::default()
        };
        let mut draw = Draw(seed);
        let requests = (0..8).map(|_| draw.request()).collect();
        Mix::start(setup, requests).run_with(&mut draw, &mut |mix| {
            // One idle connection stays for the next whole request.
            let checked = if mix.idle.len() > 1 && self.used <= self.fresh {
                self.used += 1;
                let connection = mix.idle.remove(0).into_inner();
                self.kinds[self.used % self.kinds.len()].checked_on(connection)
            } else {
                self.fresh += 1;
                self.kinds[self.fresh % self.kinds.len()].checked(mix.served.addr, None)
            };
            if let Err(error) = checked {
                mix.fail(&error);
            }
            self.reused = self.reused.max(mix.reused);
        })
    }
}

/// A broken request runs before each step of the others, in turn on a new connection and on one
/// that had a whole request before. The others share connections too.
#[test]
fn a_broken_request_changes_no_other_reply() {
    let mut broken = Broken::from(0);
    let mut changed = String::new();
    for seed in 0..4 {
        let ran = broken.mix(seed);
        assert_apart(seed, &ran);
        compare(seed, &ran, &mut changed);
    }
    assert!(changed.is_empty(), "{changed}");
    let Broken {
        kinds,
        fresh,
        used,
        reused,
    } = broken;
    assert!(
        fresh >= kinds.len() && used >= kinds.len() && reused > 0,
        "{fresh} broken requests on new connections, {used} on used ones, {reused} requests on \
         used connections"
    );
}

/// Writes a request that ends at its memory limit and a drawn one at once on one connection,
/// beside three drawn ones.
fn pipelined(seed: u64) -> Ran {
    let mut draw = Draw(seed);
    let mut requests = vec![draw.request_of(&LIMITED[0])];
    requests.extend((0..4).map(|_| draw.request()));
    let mut mix = Mix::start(Setup::default(), requests);
    mix.behind.insert(0, 1);
    mix.run(&mut draw)
}

/// Two requests are written at once on one connection, and the first ends at its memory limit once
/// its body is read. The first reply ends where its own headers say, and the rest is the second.
#[test]
fn a_request_pipelined_behind_a_fatal_one_gets_its_own_reply() {
    let mut changed = String::new();
    let mut ended = BTreeSet::new();
    for seed in 0..6 {
        let ran = pipelined(seed);
        assert_apart(seed, &ran);
        assert!(ran.log.contains(LIMIT_RECORDS[0]), "{}", ran.log);
        compare(seed, &ran, &mut changed);
        ended.extend(ran.ended_beside);
    }
    assert!(changed.is_empty(), "{changed}");
    assert_beside(&ended, &LIMITED[..1]);
}

/// The variable that names the seeds of the long search: `NOVIS_APART_SEEDS=1000..1400`.
const SEARCHED: &str = "NOVIS_APART_SEEDS";

/// Runs one mix for each seed [`SEARCHED`] names, or for [`SEEDS`] without it. The seed picks a
/// plain mix or one of the disturbed ones. A failed seed prints its message, and the search goes on.
///
/// Each server pins its worker to the first CPU its process may use. So searches that run side by
/// side are quick when each has CPUs of its own, with `taskset` or `start /affinity`.
#[test]
#[ignore = "a search by hand, over the seeds that NOVIS_APART_SEEDS names"]
#[expect(
    clippy::print_stderr,
    reason = "a search runs for minutes, and names each failed seed as it finds it"
)]
fn a_long_search_finds_no_changed_reply() {
    let seeds = std::env::var(SEARCHED).map_or(SEEDS, |range| {
        range
            .split_once("..")
            .and_then(|(from, to)| Some(from.parse().ok()?..to.parse().ok()?))
            .unwrap_or_else(|| panic!("`{SEARCHED}` is `<from>..<to>`, not `{range}`"))
    });
    let failed: Vec<u64> = seeds
        .clone()
        .filter(|&seed| {
            let run = std::panic::catch_unwind(|| {
                let ran = match seed % 8 {
                    0 => interleaved(seed),
                    1 => disturbed(seed, LIMITED),
                    2 => disturbed(seed, THROWN),
                    3 => cancelled(seed, STOPS),
                    4 => cancelled(seed, RUNS_ON),
                    5 => reloaded(seed),
                    6 => Broken::from(usize::try_from(seed).expect("a seed fits")).mix(seed),
                    _ => pipelined(seed),
                };
                assert_apart(seed, &ran);
                let mut changed = String::new();
                compare(seed, &ran, &mut changed);
                assert!(changed.is_empty(), "{changed}");
            });
            if run.is_err() {
                eprintln!("seed {seed} failed");
            }
            run.is_err()
        })
        .collect();
    assert!(failed.is_empty(), "of {seeds:?}, these failed: {failed:?}");
}
