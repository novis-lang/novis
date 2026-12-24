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
//! variant, so [`Alone`] asks for each such pair once, and [`comparable`] writes `<token>` for the
//! token on both sides.
//!
//! **Each request has a token** of its own in its query, a header, its body and its session. Every
//! route prints all four before and after its waits. Another request's token in a reply or in a
//! log record is a leak even where the comparison would not show whose data it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use nvs_test::serve::{POLL, Served};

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
/// reported as stuck.
const CONFIG: &str = r#"[mode]
default = "production"

[server]
workers = 1
watchdog_margin = "60s"

[log]
target = "file:server.log"
format = "json"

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

echo Work::identity();
"##;

/// The script `/script` starts. It has statics of its own and waits on the peer too.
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
    }
}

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

/// What the test waits for.
enum Event {
    /// A request's fetch reached the peer. Sending on `release` answers it.
    Fetch {
        token: String,
        step: String,
        release: Sender<()>,
    },
    /// A request's reply is complete.
    Reply { token: String, reply: String },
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
        if sent.is_err() || released.recv().is_err() {
            return Ok(());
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
        self.head(&format!("/{}", self.kind.name), cookie, media, &body)
    }

    fn head(&self, path: &str, cookie: &str, media: &str, body: &str) -> Vec<u8> {
        let Self { variant, token, .. } = self;
        format!(
            "POST {path}?token={token}&variant={variant} HTTP/1.1\r\nHost: example.com\r\n\
             Connection: close\r\nX-Token: {token}\r\n{cookie}Content-Type: {media}\r\n\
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
        Drawn {
            kind,
            variant: self.next() % kind.variants,
            token: format!("{:016x}", self.next()),
        }
    }
}

/// What one run gave: each request with its reply, the order they ran in, and the log file.
struct Ran {
    replies: Vec<(Drawn, String)>,
    order: String,
    log: String,
}

/// A server, its peer, and the requests that run on it.
struct Mix {
    served: Served,
    events: Receiver<Event>,
    sent: Sender<Event>,
    requests: Vec<Drawn>,
    /// The open fetches: the request, the fetch's name, and what answers it.
    open: Vec<(usize, String, Sender<()>)>,
    replies: BTreeMap<usize, String>,
    order: String,
    _data: nvs_repo::Scratch,
}

impl Mix {
    /// Starts a new server for `requests`.
    fn start(requests: Vec<Drawn>) -> Self {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let (sent, events) = unbounded();
        let peer = Peer::start(sent.clone());
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "requests-apart-{}-{}",
            std::process::id(),
            STARTED.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        let peer = peer.addr.to_string();
        for (name, text) in [
            ("app.nvs", PROGRAM.replace("PEER", &peer)),
            ("child.nvs", CHILD.replace("PEER", &peer)),
            ("nvs.toml", CONFIG.to_owned()),
        ] {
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
            events,
            sent,
            requests,
            open: Vec::new(),
            replies: BTreeMap::new(),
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
                let bytes = request.head("/sign-in", "", form, "");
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
    fn run(mut self, draw: &mut Draw) -> Ran {
        let cookies = self.sign_in();
        let mut waiting: Vec<usize> = (0..self.requests.len()).collect();
        while !(waiting.is_empty() && self.open.is_empty()) {
            let next = draw.below(waiting.len() + self.open.len());
            let (index, step) = if next < waiting.len() {
                let index = waiting.remove(next);
                let request = &self.requests[index];
                let (token, bytes) = (request.token.clone(), request.bytes(&cookies[index]));
                let (addr, sent) = (self.served.addr, self.sent.clone());
                thread::spawn(move || {
                    let reply = exchange(addr, &bytes)
                        .unwrap_or_else(|error| format!("the reply was cut off: {error}"));
                    let _ = sent.send(Event::Reply { token, reply });
                });
                (index, "start".to_owned())
            } else {
                let (index, step, release) = self.open.remove(next - waiting.len());
                release.send(()).expect("the peer waits for its release");
                (index, step)
            };
            let kind = self.requests[index].kind;
            let _ = write!(self.order, " {}#{index}:{step}", kind.name);
            self.settle(index, kind.after(&step));
        }
        self.finish()
    }

    /// Waits until the request `index` is at every fetch `then` names, and until its reply is
    /// complete when none of its fetches is open or `then` names [`REPLY`].
    fn settle(&mut self, index: usize, then: &[&str]) {
        let mut fetches: BTreeSet<&str> =
            then.iter().copied().filter(|step| *step != REPLY).collect();
        loop {
            let last = fetches.is_empty() && !self.open.iter().any(|(owner, ..)| *owner == index);
            let replies = last || then.contains(&REPLY);
            if fetches.is_empty() && (!replies || self.replies.contains_key(&index)) {
                return;
            }
            let Ok(event) = self.events.recv_timeout(BOUND) else {
                self.fail(&format!(
                    "request {index} did not reach {fetches:?} or its reply within {BOUND:?}"
                ));
            };
            let token = match &event {
                Event::Fetch { token, .. } | Event::Reply { token, .. } => token,
            };
            if *token != self.requests[index].token {
                self.fail(&format!(
                    "request {index} was the only one to run, and a request with the token \
                     {token} went on"
                ));
            }
            match event {
                Event::Fetch { step, release, .. } => {
                    if !fetches.remove(step.as_str()) {
                        self.fail(&format!(
                            "request {index} fetched {step:?} out of its order"
                        ));
                    }
                    self.open.push((index, step, release));
                    // Two tasks reach the peer in either order, and the draw needs one order.
                    self.open.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
                }
                Event::Reply { reply, .. } => {
                    if !fetches.is_empty() && !replies {
                        self.fail(&format!(
                            "request {index} ended before {fetches:?}: {reply}"
                        ));
                    }
                    self.replies.insert(index, reply);
                }
            }
        }
    }

    /// Reads the log file once it has every record the requests write, and gives up the server.
    fn finish(self) -> Ran {
        let records: usize = self
            .requests
            .iter()
            .map(|request| request.kind.records)
            .sum();
        let path = self.served.dir.join("server.log");
        let start = Instant::now();
        let log = loop {
            let log = std::fs::read_to_string(&path).unwrap_or_default();
            let written = log
                .split_inclusive('\n')
                .filter(|line| line.ends_with('\n'))
                .filter(|line| self.requests.iter().any(|r| line.contains(&r.token)))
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
            order,
            ..
        } = self;
        let replies = requests
            .into_iter()
            .enumerate()
            .map(|(index, request)| {
                let reply = replies.remove(&index).expect("every request has its reply");
                (request, reply)
            })
            .collect();
        Ran {
            replies,
            order,
            log,
        }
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
    Mix::start(requests).run(&mut draw)
}

/// `reply` without what differs between two servers or two requests of one kind:
///
/// - the token, because the reply alone is asked for with another one;
/// - `Date`, because it is the time of the reply;
/// - the trace id, because it is random for each request;
/// - the session's identifier, because it is random for each session.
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
                        let attributes = rest.split_once(';').map_or("", |(_, after)| after);
                        format!("{name}: {cookie}=<session>;{}\r\n", attributes.trim_end())
                    }
                    None => line.to_owned(),
                },
                _ => line.to_owned(),
            }
        })
        .collect()
}

/// The reply of a new server to one request alone, for each kind and variant asked for so far.
#[derive(Default)]
struct Alone(BTreeMap<(&'static str, u64), String>);

impl Alone {
    fn reply(&mut self, request: &Drawn) -> &str {
        self.0
            .entry((request.kind.name, request.variant))
            .or_insert_with(|| {
                let ran = Mix::start(vec![request.clone()]).run(&mut Draw(0));
                let (request, reply) = &ran.replies[0];
                assert!(
                    reply.starts_with("HTTP/1.1 200 "),
                    "a {} request alone did not get a 200: {reply}",
                    request.kind.name
                );
                comparable(request, reply)
            })
    }
}

#[test]
fn interleaved_requests_get_the_reply_they_get_alone() {
    let mut alone = Alone::default();
    let mut changed = String::new();
    for seed in SEEDS {
        let ran = interleaved(seed);
        for (index, (request, reply)) in ran.replies.iter().enumerate() {
            let expected = alone.reply(request);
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
    assert!(changed.is_empty(), "{changed}");
    for kind in KINDS {
        for variant in 0..kind.variants {
            assert!(
                alone.0.contains_key(&(kind.name, variant)),
                "no seed of {SEEDS:?} draws the variant {variant} of {}",
                kind.name
            );
        }
    }
}

#[test]
fn no_reply_has_another_requests_token() {
    for seed in SEEDS {
        let ran = interleaved(seed);
        let tokens: Vec<&str> = ran
            .replies
            .iter()
            .map(|(request, _)| request.token.as_str())
            .collect();
        for (index, (request, reply)) in ran.replies.iter().enumerate() {
            assert!(
                reply.contains(&request.token),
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
}
