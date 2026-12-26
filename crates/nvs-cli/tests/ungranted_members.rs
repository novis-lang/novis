//! `rule:security/capability-check-at-the-door`: each member that needs a capability throws in an
//! isolate that has every capability except that one, and the message names it.
//!
//! The rows of `nvs_stdlib::registry::CAPABILITIES` are the list. [`CALLS`] and [`REQUEST_CALLS`]
//! have one call per row, and a row with no call fails, so a new member joins this test with its
//! row. The isolate keeps every other capability, so a member that asks the wrong one succeeds or
//! fails with another message here. [`OTHER_CALLS`] has the doors with no row of their own.

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::thread;

use nvs_config::Cap;
use nvs_stdlib::registry::CAPABILITIES;

/// The settings of the case. Every capability a call needs is granted, for all that call reaches.
const SETTINGS: &str = r#"
[capabilities]
fs.read = ["."]
fs.write = ["."]
script.spawn = true
net.connect = ["127.0.0.1"]
net.internal = ["127.0.0.1"]
net.listen = ["127.0.0.1:0"]
net.local = ["."]
process.exec = true
debug.trace = ["."]
debug.profile = ["."]
db.connect = ["main"]
db.open = true
db.schema = ["main"]
ldap.connect = ["corp"]
ldap.open = ["127.0.0.1"]
mail.send = ["main"]
imap.connect = ["inbox"]
file_transfer.connect = ["partner"]
cache.shared = true
queue.purge = ["jobs"]
env = true

[db.main]
driver = "sqlite"
path = "main.db"

[queue]
connection = "main"
workers = 0

[cache.shared]
url = "redis://127.0.0.1:9"

[storage.files]
root = "disk"

[imap.inbox]
directory = "mailbox"

[file_transfer.partner]
directory = "disk"
"#;

/// The tables of `Core\Queue`, which the parent makes before a child pushes a job.
const TABLES: &str = r"
$db->execute('create table nvs_jobs (id integer primary key autoincrement,
    queue varchar(255) not null, script text not null, args text, state smallint not null,
    attempts integer not null, max_attempts integer not null, backoff_ms bigint not null,
    run_at bigint not null, tag varchar(255), dedupe_key varchar(255), dedupe_pending varchar(255),
    created_at bigint not null, claimed_at bigint, errors text, grants text, limits text,
    non_transactional smallint, token text,
    constraint nvs_jobs_dedupe unique (dedupe_pending))', []);
$db->execute('create table nvs_dead_jobs (id bigint not null, queue varchar(255) not null,
    script text not null, args text, attempts integer not null, max_attempts integer not null,
    backoff_ms bigint not null, run_at bigint not null, tag varchar(255),
    dedupe_key varchar(255), created_at bigint not null, failed_at bigint not null,
    errors text not null, token text, primary key (id))', []);
";

/// A zip archive with the file `a.txt`, as Base64. A call writes it as `ARCHIVE`.
const ARCHIVE: &str = "UEsDBBQAAAAAAAAAIQDHp4s7BAAAAAQAAAAFAAAAYS50eHR0ZXh0UEsBAhQAFAAAAAAAAAAhAMenizsEAAAA\
                       BAAAAAUAAAAAAAAAAAAAAIABAAAAAGEudHh0UEsFBgAAAAABAAEAMwAAACcAAAAAAA==";

/// One call per row that needs no request: the class, the member, the capability of the row and the
/// statements. `URL` is the address of a server that answers every request with `200`, without its
/// scheme. A name that starts with `made` must not exist after the run.
const CALLS: &[(&str, &str, Cap, &str)] = &[
    (r"Core\Env", "get", Cap::Env, r"Core\Env::get('PATH');"),
    (
        r"Core\Env",
        "secret",
        Cap::Env,
        r"Core\Env::secret('PATH');",
    ),
    (r"Core\Env", "all", Cap::Env, r"Core\Env::all();"),
    (
        r"Core\Config",
        "get",
        Cap::Env,
        r"Core\Config::get('db.main.password');",
    ),
    (
        r"Core\Config",
        "secret",
        Cap::Env,
        r"Core\Config::secret('PATH');",
    ),
    (
        r"Core\IO",
        "read",
        Cap::FsRead,
        r"Core\IO::read('note.txt');",
    ),
    (
        r"Core\IO",
        "readText",
        Cap::FsRead,
        r"Core\IO::readText('note.txt');",
    ),
    (
        r"Core\IO",
        "readBytes",
        Cap::FsRead,
        r"Core\IO::readBytes('note.txt');",
    ),
    (
        r"Core\IO",
        "lines",
        Cap::FsRead,
        r"Core\IO::lines('note.txt');",
    ),
    (
        r"Core\IO",
        "exists",
        Cap::FsRead,
        r"Core\IO::exists('note.txt');",
    ),
    (
        r"Core\IO",
        "isFile",
        Cap::FsRead,
        r"Core\IO::isFile('note.txt');",
    ),
    (
        r"Core\IO",
        "isDirectory",
        Cap::FsRead,
        r"Core\IO::isDirectory('disk');",
    ),
    (
        r"Core\IO",
        "isReadable",
        Cap::FsRead,
        r"Core\IO::isReadable('note.txt');",
    ),
    (
        r"Core\IO",
        "size",
        Cap::FsRead,
        r"Core\IO::size('note.txt');",
    ),
    (
        r"Core\IO",
        "modifiedAt",
        Cap::FsRead,
        r"Core\IO::modifiedAt('note.txt');",
    ),
    (
        r"Core\IO",
        "metadata",
        Cap::FsRead,
        r"Core\IO::metadata('note.txt');",
    ),
    (r"Core\IO", "list", Cap::FsRead, r"Core\IO::list('disk');"),
    (
        r"Core\IO",
        "walk",
        Cap::FsRead,
        r"foreach (Core\IO::walk('disk') as var $entry) { echo 'entry'; }",
    ),
    (
        r"Core\IO",
        "canonicalize",
        Cap::FsRead,
        r"Core\IO::canonicalize('note.txt');",
    ),
    (
        r"Core\IO",
        "within",
        Cap::FsRead,
        r"Core\IO::within('disk', 'a.txt');",
    ),
    (
        r"Core\IO",
        "copy",
        Cap::FsRead,
        r"Core\IO::copy('note.txt', 'made-copy-read');",
    ),
    (
        r"Core\IO",
        "open",
        Cap::FsRead,
        r"Core\IO::open('note.txt', Core\IO::FileMode::Read);",
    ),
    (
        r"Core\IO",
        "write",
        Cap::FsWrite,
        r"Core\IO::write('made-write', 'x');",
    ),
    (
        r"Core\IO",
        "append",
        Cap::FsWrite,
        r"Core\IO::append('made-append', 'x');",
    ),
    (
        r"Core\IO",
        "writeStream",
        Cap::FsWrite,
        r"Core\IO::writeStream('made-stream', ['x' as bytes]);",
    ),
    (
        r"Core\IO",
        "isWritable",
        Cap::FsWrite,
        r"Core\IO::isWritable('note.txt');",
    ),
    (
        r"Core\IO",
        "copy",
        Cap::FsWrite,
        r"Core\IO::copy('note.txt', 'made-copy');",
    ),
    (
        r"Core\IO",
        "move",
        Cap::FsWrite,
        r"Core\IO::move('note.txt', 'made-move');",
    ),
    (
        r"Core\IO",
        "makeDirectory",
        Cap::FsWrite,
        r"Core\IO::makeDirectory('made-directory');",
    ),
    (
        r"Core\IO",
        "remove",
        Cap::FsWrite,
        r"Core\IO::remove('note.txt');",
    ),
    (
        r"Core\IO",
        "removeDirectory",
        Cap::FsWrite,
        r"Core\IO::removeDirectory('empty');",
    ),
    (
        r"Core\IO",
        "createTemporaryDirectory",
        Cap::FsWrite,
        r"Core\IO::createTemporaryDirectory();",
    ),
    (
        r"Core\IO",
        "open",
        Cap::FsWrite,
        r"Core\IO::open('made-open', Core\IO::FileMode::Write);",
    ),
    (
        r"Core\Process",
        "run",
        Cap::ProcessExec,
        r"Core\Process::run('made-program', []);",
    ),
    (
        r"Core\Process",
        "spawn",
        Cap::ProcessExec,
        r"var $started = Core\Process::spawn('made-program', []);",
    ),
    (
        r"Core\Http",
        "allowUrl",
        Cap::NetConnect,
        r"Core\Http::allowUrl('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "get",
        Cap::NetConnect,
        r"Core\Http\Client::get('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "post",
        Cap::NetConnect,
        r"Core\Http\Client::post('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "put",
        Cap::NetConnect,
        r"Core\Http\Client::put('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "patch",
        Cap::NetConnect,
        r"Core\Http\Client::patch('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "delete",
        Cap::NetConnect,
        r"Core\Http\Client::delete('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "head",
        Cap::NetConnect,
        r"Core\Http\Client::head('http://URL');",
    ),
    (
        r"Core\Http\Client",
        "request",
        Cap::NetConnect,
        r"Core\Http\Client::request(Core\Http\Method::Get, 'http://URL');",
    ),
    (
        r"Core\Http\Client",
        "openStream",
        Cap::NetConnect,
        r"Core\Http\Client::openStream(Core\Http\Method::Get, 'http://URL');",
    ),
    (
        r"Core\Http\Client",
        "openSocket",
        Cap::NetConnect,
        r"Core\Http\Client::openSocket('ws://URL');",
    ),
    (
        r"Core\Http\Part",
        "file",
        Cap::FsRead,
        r"Core\Http\Part::file('note.txt');",
    ),
    (
        r"Core\Http\Stream",
        "saveTo",
        Cap::FsWrite,
        r"var $stream = Core\Http\Client::openStream(Core\Http\Method::Get, 'http://URL');
        $stream->saveTo('made-download', 100);",
    ),
    (
        r"Core\Net",
        "connect",
        Cap::NetConnect,
        r"Core\Net::connect('127.0.0.1', 9, 1s);",
    ),
    (
        r"Core\Net",
        "listen",
        Cap::NetListen,
        r"Core\Net::listen('127.0.0.1', 0);",
    ),
    (
        r"Core\Net",
        "bindDatagram",
        Cap::NetListen,
        r"Core\Net::bindDatagram('127.0.0.1', 0);",
    ),
    (
        r"Core\Net",
        "connectLocal",
        Cap::NetLocal,
        r"Core\Net::connectLocal('made.sock', 1s);",
    ),
    (
        r"Core\Net",
        "listenLocal",
        Cap::NetLocal,
        r"Core\Net::listenLocal('made.sock');",
    ),
    (
        r"Core\Net\Datagram",
        "send",
        Cap::NetConnect,
        r"var $socket = Core\Net::bindDatagram('127.0.0.1', 0);
        $socket->send('127.0.0.1', 9, 'x' as bytes, 1s);",
    ),
    (
        r"Core\Cache",
        "shared",
        Cap::CacheShared,
        r"Core\Cache::shared();",
    ),
    (
        r"Core\RateLimit",
        "consume",
        Cap::CacheShared,
        r"Core\RateLimit::consume('a', 1, 1m);",
    ),
    (
        r"Core\Mail",
        "send",
        Cap::MailSend,
        r"Core\Mail::send('main', ['a@example.com'], 'Hi', 'Hi');",
    ),
    (
        r"Core\Mail\Attachment",
        "fromFile",
        Cap::FsRead,
        r"Core\Mail\Attachment::fromFile('note.txt');",
    ),
    (
        r"Core\Mail\Attachment",
        "inlineFile",
        Cap::FsRead,
        r"Core\Mail\Attachment::inlineFile('note.txt');",
    ),
    (
        r"Core\Db",
        "connect",
        Cap::DbConnect,
        r"Core\Db::connect('main');",
    ),
    (
        r"Core\Db",
        "open",
        Cap::DbOpen,
        r"Core\Db::open({ driver: Core\Db\Driver::Postgres, host: '127.0.0.1', port: 9,
            database: 'a', user: 'a', password: 'a' });",
    ),
    (
        r"Core\Db",
        "open",
        Cap::FsRead,
        r"Core\Db::open({ driver: Core\Db\Driver::Sqlite, path: 'main.db' });",
    ),
    (
        r"Core\Db\Schema",
        "applySafe",
        Cap::DbSchema,
        r"var $schema = Core\Db\Schema::fromArray(['tables' => []]);
        $schema->applySafe(Core\Db::connect('main'));",
    ),
    (
        r"Core\Db\Schema",
        "applyIncludingRisky",
        Cap::DbSchema,
        r"var $schema = Core\Db\Schema::fromArray(['tables' => []]);
        $schema->applyIncludingRisky(Core\Db::connect('main'));",
    ),
    (
        r"Core\Ldap",
        "connect",
        Cap::LdapConnect,
        r"Core\Ldap::connect('corp');",
    ),
    (
        r"Core\Ldap",
        "open",
        Cap::LdapOpen,
        r"Core\Ldap::open({ url: 'ldaps://127.0.0.1:9' });",
    ),
    (
        r"Core\Imap",
        "open",
        Cap::ImapConnect,
        r"Core\Imap::open('inbox');",
    ),
    (
        r"Core\FileTransfer",
        "open",
        Cap::FileTransferConnect,
        r"Core\FileTransfer::open('partner');",
    ),
    (
        r"Core\Queue",
        "push",
        Cap::ScriptSpawn,
        r"Core\Queue::push('job.nvs', { queue: 'jobs' });",
    ),
    (
        r"Core\Queue",
        "delete",
        Cap::QueuePurge,
        r"Core\Queue::delete(Core\Queue::push('job.nvs', { queue: 'jobs' }));",
    ),
    (
        r"Core\Queue",
        "retry",
        Cap::QueuePurge,
        r"Core\Queue::retry(Core\Queue::push('job.nvs', { queue: 'jobs' }));",
    ),
    (
        r"Core\Queue",
        "purge",
        Cap::QueuePurge,
        r"Core\Queue::purge('jobs');",
    ),
    (
        r"Core\Queue",
        "jobs",
        Cap::QueuePurge,
        r"Core\Queue::jobs('jobs', Core\Queue\State::Pending, 1);",
    ),
    (
        r"Core\Storage",
        "put",
        Cap::FsWrite,
        r"Core\Storage::put('files', 'made', 'x' as bytes);",
    ),
    (
        r"Core\Storage",
        "get",
        Cap::FsRead,
        r"Core\Storage::get('files', 'a.txt');",
    ),
    (
        r"Core\Storage",
        "delete",
        Cap::FsWrite,
        r"Core\Storage::delete('files', 'a.txt');",
    ),
    (
        r"Core\Storage",
        "list",
        Cap::FsRead,
        r"Core\Storage::list('files');",
    ),
    (
        r"Core\Zip",
        "extract",
        Cap::FsRead,
        r"Core\Zip::extract(Core\Encoding::fromBase64('ARCHIVE'), 'empty');",
    ),
    (
        r"Core\Zip",
        "extract",
        Cap::FsWrite,
        r"Core\Zip::extract(Core\Encoding::fromBase64('ARCHIVE'), 'made-extract');",
    ),
    (
        r"Core\Zip",
        "createForFile",
        Cap::FsWrite,
        r"Core\Zip::createForFile('made.zip');",
    ),
    (
        r"Core\WebPush",
        "send",
        Cap::NetConnect,
        r#"var $to = Core\WebPush::subscription('{"endpoint":"https://127.0.0.1:9/abc","keys":{"p256dh":'
            . '"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",'
            . '"auth":"BTBZMqHH6r4Tts7J_aSIgg"}}');
        var $vapid = Core\Crypto::generateKeyPair(Core\Crypto\KeyKind::P256);
        Core\WebPush::send($to, 'x' as bytes, $vapid, 'mailto:admin@example.com');"#,
    ),
    (
        r"Core\Debug",
        "startTrace",
        Cap::DebugTrace,
        r"Core\Debug::startTrace('made-trace');",
    ),
    (
        r"Core\Debug",
        "startProfile",
        Cap::DebugProfile,
        r"Core\Debug::startProfile('made-profile');",
    ),
];

/// The doors with no row in `CAPABILITIES`: `spawn script`, and what a block that names a folder
/// needs besides its own capability. Each is the name the message has, the capability and the
/// statements.
const OTHER_CALLS: &[(&str, Cap, &str)] = &[
    (
        "`spawn script`",
        Cap::ScriptSpawn,
        "await spawn script 'job.nvs';",
    ),
    (
        "`spawn script`",
        Cap::ScriptSpawn,
        "await spawn script Job::run;",
    ),
    (
        r"Core\Imap::open",
        Cap::FsRead,
        r"Core\Imap::open('inbox');",
    ),
    (
        r"Core\Imap\Folder::delete",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->delete(1);",
    ),
    (
        r"Core\Imap\Folder::move",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->move(1, 'Sent');",
    ),
    (
        r"Core\Imap\Folder::markSeen",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->markSeen(1);",
    ),
    (
        r"Core\Imap\Folder::markUnseen",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->markUnseen(1);",
    ),
    (
        r"Core\Imap\Folder::flag",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->flag(1, 'urgent');",
    ),
    (
        r"Core\Imap\Folder::unflag",
        Cap::FsWrite,
        r"Core\Imap::open('inbox')->folder('INBOX')->unflag(1, 'urgent');",
    ),
    (
        r"Core\FileTransfer::open",
        Cap::FsRead,
        r"Core\FileTransfer::open('partner');",
    ),
    (
        r"Core\FileTransfer\Connection::write",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->write('made-sent', 'x' as bytes);",
    ),
    (
        r"Core\FileTransfer\Connection::append",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->append('made-appended', 'x' as bytes);",
    ),
    (
        r"Core\FileTransfer\Connection::move",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->move('a.txt', 'made-moved');",
    ),
    (
        r"Core\FileTransfer\Connection::remove",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->remove('a.txt');",
    ),
    (
        r"Core\FileTransfer\Connection::makeDirectory",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->makeDirectory('made-folder');",
    ),
    (
        r"Core\FileTransfer\Connection::removeDirectory",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->removeDirectory('empty');",
    ),
    (
        r"Core\FileTransfer\Connection::setPermissions",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->setPermissions('a.txt', 0o600);",
    ),
    (
        r"Core\FileTransfer\Connection::setModifiedAt",
        Cap::FsWrite,
        r"Core\FileTransfer::open('partner')->setModifiedAt('a.txt', Core\Time::now());",
    ),
];

/// One call per row that needs a request: the row, the statements and the request.
const REQUEST_CALLS: &[(&str, &str, Cap, &str, &str)] = &[
    (
        r"Core\Response",
        "sendFile",
        Cap::FsRead,
        r"Core\Response::sendFile('note.txt');",
        "--METHOD--\nGET\n--PATH--\n/\n",
    ),
    (
        r"Core\Socket",
        "upgrade",
        Cap::ScriptSpawn,
        r"Core\Socket::upgrade('job.nvs');",
        "--METHOD--\nGET\n--PATH--\n/\n--HEADERS--\nhost: example.com\nconnection: Upgrade\n\
         upgrade: websocket\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\n\
         sec-websocket-version: 13\n",
    ),
    (
        r"Core\Sse",
        "upgrade",
        Cap::ScriptSpawn,
        r"Core\Sse::upgrade('job.nvs');",
        "--METHOD--\nGET\n--PATH--\n/\n--HEADERS--\nhost: example.com\naccept: text/event-stream\n",
    ),
    (
        r"Core\Request\Part",
        "saveTo",
        Cap::FsWrite,
        r"foreach (Core\Request::files() as var $part) { $part->saveTo('made-upload'); }",
        "--METHOD--\nPOST\n--PATH--\n/\n--HEADERS--\nhost: example.com\n\
         content-type: multipart/form-data; boundary=edge\n--BODY_CRLF--\n--edge\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\n\
         Content-Type: text/plain\n\ntext\n--edge--\n",
    ),
];

/// Every call that needs no request: the name the message has, the capability and the statements.
fn calls() -> Vec<(String, Cap, &'static str)> {
    CALLS
        .iter()
        .map(|(class, member, cap, call)| (format!("{class}::{member}"), *cap, *call))
        .chain(
            OTHER_CALLS
                .iter()
                .map(|(name, cap, call)| ((*name).to_owned(), *cap, *call)),
        )
        .collect()
}

/// The case's folder, with every file a call reads.
fn folder(case: &str) -> nvs_repo::Scratch {
    let dir = nvs_repo::scratch_private(&format!("ungranted-members-{case}"));
    for inner in ["disk/empty", "empty", "mailbox/INBOX", "mailbox/Sent"] {
        fs::create_dir_all(dir.join(inner)).expect("the case's folder is created");
    }
    for (name, text) in [
        ("note.txt", "note"),
        ("disk/a.txt", "text"),
        ("job.nvs", "<?nvs\n"),
        ("mailbox/INBOX/1.eml", "Subject: Hi\r\n\r\nHi\r\n"),
    ] {
        fs::write(dir.join(name), text).expect("the case's file is written");
    }
    dir
}

/// Runs `nvs run` with `args` in `dir`, and returns what it printed.
fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .arg("--no-init")
        .arg("run")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Reads one request's head from `stream` and answers it with a short `200`.
fn greeted(mut stream: TcpStream) {
    let Ok(reading) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(reading).lines().map_while(Result::ok) {
        if line.is_empty() {
            break;
        }
    }
    let _ =
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntext");
}

/// Binds a free loopback port and answers every connection on a thread of its own.
fn server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
    let addr = listener
        .local_addr()
        .expect("a bound socket has an address");
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            thread::spawn(move || greeted(stream));
        }
    });
    addr
}

/// `call` in a `try` of its own method. It prints `label` and the message, or `label` and `done`
/// where nothing was thrown.
fn tried(label: usize, call: &str) -> String {
    format!(
        "class Call{label} {{\n    public static function run(): void {{\n        try {{\n            \
         {call}\n            echo \"\\n{label}: done\\n\";\n        }} catch (Throwable $error) {{\n            \
         echo \"\\n{label}: \", $error->message, \"\\n\";\n        }}\n    }}\n}}\nCall{label}::run();\n"
    )
}

/// What `out` says for the call `label`.
fn said(out: &str, label: usize) -> &str {
    let start = format!("{label}: ");
    out.lines()
        .find_map(|line| line.strip_prefix(&start))
        .unwrap_or("nothing was printed")
}

/// Whether `said` is the refusal of `member` that names `cap`.
fn refuses(said: &str, member: &str, cap: Cap) -> bool {
    said.trim_start_matches('`')
        .starts_with(member.trim_start_matches('`'))
        && said.contains(&format!("needs the capability `{}`", cap.name()))
}

/// The names in `dir` and in its `disk` that start with `made`.
fn made(dir: &Path) -> Vec<String> {
    [dir.to_path_buf(), dir.join("disk")]
        .iter()
        .flat_map(|at| fs::read_dir(at).expect("the case's folder is read"))
        .map(|entry| {
            let entry = entry.expect("the entry is read");
            entry.file_name().to_string_lossy().into_owned()
        })
        .filter(|name| name.starts_with("made"))
        .collect()
}

/// Every row that names a capability has a call here, and every call but [`OTHER_CALLS`] a row.
#[test]
fn every_row_with_a_capability_has_a_call() {
    let named = |class: &str, member: &str, cap: Cap| format!("{class}::{member}: {}", cap.name());
    let rows: Vec<String> = CAPABILITIES
        .iter()
        .filter_map(|(class, member, cap)| Some(named(class, member, (*cap)?)))
        .collect();
    let calls: Vec<String> = CALLS
        .iter()
        .map(|(class, member, cap, _)| named(class, member, *cap))
        .chain(
            REQUEST_CALLS
                .iter()
                .map(|(class, member, cap, ..)| named(class, member, *cap)),
        )
        .collect();
    let without: Vec<&String> = rows.iter().filter(|row| !calls.contains(row)).collect();
    let stale: Vec<&String> = calls.iter().filter(|call| !rows.contains(call)).collect();
    assert!(
        without.is_empty() && stale.is_empty(),
        "add a call to `CALLS` or `REQUEST_CALLS` for each row without one: {without:?}\n\
         and remove each call without a row: {stale:?}"
    );
}

/// Each member throws in a child that has every capability except the one its row names, and
/// changes nothing.
#[test]
fn a_member_throws_without_the_one_capability_its_row_names() {
    let dir = folder("child");
    let url = format!("{}/", server());
    let calls = calls();
    let mut parent = format!("<?nvs\nvar $db = Core\\Db::connect('main');\n{TABLES}");
    for cap in Cap::ALL {
        let mut child =
            String::from("<?nvs\nclass Job {\n    public static function run(): void {}\n}\n");
        let mut any = false;
        for (label, (_, asked, call)) in calls.iter().enumerate() {
            if asked == cap {
                let call = call.replace("URL", &url).replace("ARCHIVE", ARCHIVE);
                child.push_str(&tried(label, &call));
                any = true;
            }
        }
        if !any {
            continue;
        }
        let name = format!("without-{}.nvs", cap.name());
        fs::write(dir.join(&name), child).expect("the child is written");
        let kept: Vec<String> = Cap::ALL
            .iter()
            .filter(|other| *other != cap)
            .map(|other| format!("'{}'", other.name()))
            .collect();
        let _ = writeln!(
            parent,
            "echo (await spawn script '{name}' with(grants: [{}], output: 'capture'))->output;",
            kept.join(", ")
        );
    }
    fs::write(dir.join("nvs.toml"), SETTINGS).expect("the settings file is written");
    fs::write(dir.join("main.nvs"), parent).expect("the program is written");

    let out = run(&dir, &["main.nvs"]);
    let mut wrong = String::new();
    for (label, (member, cap, _)) in calls.iter().enumerate() {
        let said = said(&out, label);
        if !refuses(said, member, *cap) {
            let _ = writeln!(wrong, "{member} without `{}`: {said}", cap.name());
        }
    }
    assert!(wrong.is_empty(), "{wrong}\nthe run printed:\n{out}");
    assert_eq!(made(&dir), Vec::<String>::new(), "a refused call wrote");
    for kept in [
        "note.txt",
        "empty",
        "disk/a.txt",
        "disk/empty",
        "mailbox/INBOX/1.eml",
    ] {
        assert!(dir.join(kept).exists(), "a refused call removed `{kept}`");
    }
    assert!(
        !dir.join("mailbox/INBOX/1.flags").exists(),
        "a refused call wrote the flags of a message"
    );
}

/// Each member that needs a request throws where the settings grant every capability except the one
/// its row names. The same run with every grant works, so the refusal is about the grant alone.
#[test]
fn a_member_of_a_request_throws_without_the_one_capability_its_row_names() {
    let mut wrong = String::new();
    for (at, (class, member, cap, call, request)) in REQUEST_CALLS.iter().enumerate() {
        let member = format!("{class}::{member}");
        let dir = folder(&format!("request-{at}"));
        let grant = format!("{} = ", cap.name());
        // An empty list, because a capability the settings leave out can have a default.
        let without: Vec<String> = SETTINGS
            .lines()
            .map(|line| {
                if line.starts_with(&grant) {
                    format!("{grant}[]")
                } else {
                    line.to_owned()
                }
            })
            .collect();
        for (name, text) in [
            ("main.nvs", format!("<?nvs\n{}", tried(0, call))),
            ("at.nvsr", (*request).to_owned()),
            ("nvs.toml", without.join("\n")),
        ] {
            fs::write(dir.join(name), text).expect("the case's file is written");
        }
        let out = run(&dir, &["--request", "at.nvsr", "main.nvs"]);
        if !refuses(said(&out, 0), &member, *cap) || !made(&dir).is_empty() {
            let _ = writeln!(wrong, "{member} without `{}`:\n{out}", cap.name());
        }

        fs::write(dir.join("nvs.toml"), SETTINGS).expect("the settings file is written");
        let out = run(&dir, &["--request", "at.nvsr", "main.nvs"]);
        // `sendFile` replaces the output with the file, so `done` is not printed there.
        if said(&out, 0) != "done" && !out.contains("note") {
            let _ = writeln!(wrong, "{member} with every grant:\n{out}");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
