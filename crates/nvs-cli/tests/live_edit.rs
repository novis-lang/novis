//! `rule:config/an-edit-reaches-the-next-request-without-a-restart`, from outside
//! the process: the built `nvs serve` over a program in a directory of its own,
//! an edit to that directory, and the answer a request gets afterwards.
//!
//! Every case goes through [`Server`]. It starts the binary this test was built
//! beside on a port the platform chose, reads the port back from the
//! `listening on` line, and answers each request over a fresh HTTP/1.0
//! connection, so the body ends where the connection does and no framing is
//! parsed. A WebSocket is opened by [`Server::websocket`], which reads short
//! text frames and nothing else. An edit is observed by polling:
//! [`Server::awaits`] asks until the answer is the one wanted or [`BOUND`] runs
//! out, and the failure message says what the last answer was. The bound is far above what the rule allows an
//! idle server — `revalidate_freq` plus `settle` — so a pass is never a race
//! against a slow machine, and a fail means the edit never arrived.
//!
//! The program lives under `CARGO_TARGET_TMPDIR`, inside the build directory,
//! and is removed when its [`Server`] is dropped.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::{self, POLL, Served};

/// How long an edit has to reach a request before the case fails.
const BOUND: Duration = Duration::from_secs(30);

/// How long a swap has to reach a request when it waits for the rest of one
/// compile of `heavy.nvs` and the whole of the next one. `first` is how long
/// the server took to start and give its first answer, which includes one
/// whole compile of the same program.
///
/// Beside every other test binary, that compile can take many times longer
/// than it does alone. `first` is measured under the same load, so the bound
/// grows with it.
fn after_two_compiles(first: Duration) -> Duration {
    BOUND + first * 2
}

/// `[mode] default` written out, so a case about production does not depend on
/// what a configuration with nothing in it starts in.
const PRODUCTION: &str = "[mode]\ndefault = \"production\"\n";

/// One answer: the status code and the body, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    status: u16,
    body: String,
}

/// A running `nvs serve` over a program in its own directory.
///
/// Dropping it stops the process and removes the directory.
struct Server {
    served: Served,
    /// The private data folder every `nvs` run of this server is given.
    _data: nvs_repo::Scratch,
}

impl std::ops::Deref for Server {
    type Target = Served;

    fn deref(&self) -> &Served {
        &self.served
    }
}

impl Server {
    /// Writes `files` — each a path relative to the program's directory and its
    /// text — into a fresh directory named for `case`, and starts `nvs serve
    /// app.nvs` there, on a free loopback port.
    ///
    /// The server runs with that directory as its working directory, so an
    /// `nvs.toml` among `files` is the configuration it reads.
    ///
    /// # Panics
    ///
    /// When the process cannot start, or does not print its `listening on`
    /// line within [`nvs_test::serve::BOOT`]; the message carries what it wrote to standard
    /// error.
    fn start(case: &str, files: &[(&str, &str)]) -> Self {
        Self::start_after(case, files, &[])
    }

    /// [`Server::start`], which first runs `nvs` with `first` as its arguments
    /// in the program's directory, unless `first` is empty.
    ///
    /// # Panics
    ///
    /// As [`Server::start`] does, and when that first command fails.
    fn start_after(case: &str, files: &[(&str, &str)], first: &[&str]) -> Self {
        Self::launch(case, files, &[], first, Some("app.nvs"))
    }

    /// [`Server::start`], which also makes each link in `links` point at its
    /// directory ([`point`]) and serves `entry` rather than `app.nvs`.
    fn serving(case: &str, files: &[(&str, &str)], links: &[(&str, &str)], entry: &str) -> Self {
        Self::launch(case, files, links, &[], Some(entry))
    }

    /// [`Server::start`] with no file named, so the server answers from the
    /// `[[server.mount]]` table its `nvs.toml` writes.
    fn mounting(case: &str, files: &[(&str, &str)]) -> Self {
        Self::launch(case, files, &[], &[], None)
    }

    /// Writes `files`, makes `links`, runs `first` unless it is empty, and
    /// starts `nvs serve entry`, or `nvs serve` where `entry` is `None`.
    fn launch(
        case: &str,
        files: &[(&str, &str)],
        links: &[(&str, &str)],
        first: &[&str],
        entry: Option<&str>,
    ) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("live-edit-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        for (path, text) in files {
            write_file(&dir.join(path), text);
        }
        for (link, target) in links {
            point(&dir.join(link), &dir.join(target));
        }
        let data = nvs_repo::scratch_private("nvsdata");
        if !first.is_empty() {
            serve::succeeds(
                Command::new(env!("CARGO_BIN_EXE_nvs"))
                    .arg("--data")
                    .arg(&*data)
                    .args(first)
                    .current_dir(&dir),
            );
        }

        // A program with `heavy.nvs` is slow to compile on purpose, and the
        // server compiles it before it listens.
        let boot = if files.iter().any(|(path, _)| path.ends_with("heavy.nvs")) {
            serve::SLOW_BOOT
        } else {
            serve::BOOT
        };
        let served = Served::spawn_within(
            Command::new(env!("CARGO_BIN_EXE_nvs"))
                .arg("--data")
                .arg(&*data)
                .arg("serve")
                .args(entry)
                .args(["--listen", "127.0.0.1:0"])
                .current_dir(&dir),
            dir,
            boot,
        );
        Self {
            served,
            _data: data,
        }
    }

    /// One `GET` of `path`, on a connection of its own.
    ///
    /// # Panics
    ///
    /// When the server does not answer, or answers something that is not HTTP.
    fn get(&self, path: &str) -> Answer {
        let mut stream = TcpStream::connect(self.addr)
            .unwrap_or_else(|error| panic!("{} does not answer: {error}", self.addr));
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        write!(stream, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n")
            .expect("the request is sent");
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .unwrap_or_else(|error| panic!("the answer to `{path}` was cut off: {error}"));
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text
            .split_once("\r\n\r\n")
            .unwrap_or_else(|| panic!("the answer to `{path}` has no header block: {text}"));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("the answer to `{path}` has no status: {head}"));
        Answer {
            status,
            body: body.to_owned(),
        }
    }

    /// Polls `path` until `wanted` holds of its answer, and returns that answer.
    ///
    /// # Panics
    ///
    /// When [`BOUND`] runs out first. The message names `what` was awaited, the
    /// last answer and what the server wrote to standard error.
    fn awaits(&self, path: &str, what: &str, wanted: impl Fn(&Answer) -> bool) -> Answer {
        let started = Instant::now();
        loop {
            let answer = self.get(path);
            if wanted(&answer) {
                return answer;
            }
            if started.elapsed() > BOUND {
                let said = self.said();
                panic!(
                    "{what} did not happen within {BOUND:?}; the last answer was {answer:?}, \
                     and the server wrote: {said}"
                );
            }
            thread::sleep(POLL);
        }
    }

    /// Polls `path` until it answers `200` with exactly `body`.
    fn awaits_body(&self, path: &str, body: &str) -> Answer {
        self.awaits(path, &format!("`{path}` answering `{body}`"), |answer| {
            answer.status == 200 && answer.body == body
        })
    }

    /// Waits until the server has written `text` to standard error. Standard
    /// error is one ordered stream, so every line written before `text` has
    /// arrived too.
    ///
    /// # Panics
    ///
    /// When [`BOUND`] runs out first.
    fn awaits_said(&self, text: &str) {
        let started = Instant::now();
        while !self.said().contains(text) {
            assert!(
                started.elapsed() <= BOUND,
                "the server did not write `{text}` within {BOUND:?}; it wrote: {}",
                self.said()
            );
            thread::sleep(POLL);
        }
    }

    /// Writes `text` to `path`, relative to the program's directory, creating
    /// any directory it needs.
    fn write(&self, path: &str, text: &str) {
        write_file(&self.dir.join(path), text);
    }

    /// Opens a WebSocket on `path`, on a connection of its own.
    ///
    /// # Panics
    ///
    /// When the server does not answer `101`.
    fn websocket(&self, path: &str) -> WebSocket {
        let mut stream = TcpStream::connect(self.addr)
            .unwrap_or_else(|error| panic!("{} does not answer: {error}", self.addr));
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: \
             Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: \
             13\r\n\r\n"
        )
        .expect("the upgrade is sent");
        // Read a byte at a time, so no frame after the header block is taken
        // with it.
        let mut head = Vec::new();
        let mut byte = [0; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream
                .read_exact(&mut byte)
                .unwrap_or_else(|error| panic!("the upgrade of `{path}` was cut off: {error}"));
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head);
        assert!(
            head.starts_with("HTTP/1.1 101 "),
            "`{path}` did not switch protocols: {head}"
        );
        WebSocket { stream }
    }

    /// Deletes `path`, relative to the program's directory.
    fn remove(&self, path: &str) {
        let path = self.dir.join(path);
        std::fs::remove_file(&path).unwrap_or_else(|error| {
            panic!("`{}` could not be removed: {error}", path.display());
        });
    }
}

/// One open WebSocket, which sends and reads short text frames only.
///
/// Dropping it closes the connection.
struct WebSocket {
    stream: TcpStream,
}

impl WebSocket {
    /// Sends `text` as one frame and returns the text of the next frame.
    ///
    /// # Panics
    ///
    /// When `text` or the answer is 126 bytes or longer, or the answer is not
    /// one unmasked text frame.
    fn ask(&mut self, text: &str) -> String {
        const MASK: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];
        let len = u8::try_from(text.len())
            .ok()
            .filter(|len| *len < 126)
            .expect("a frame this client sends is shorter than 126 bytes");
        // A final text frame, masked: a client must mask every frame it sends.
        let mut frame = vec![0x81, 0x80 | len];
        frame.extend_from_slice(&MASK);
        frame.extend(text.bytes().zip(MASK.iter().cycle()).map(|(b, m)| b ^ m));
        self.stream.write_all(&frame).expect("the frame is sent");

        let mut head = [0; 2];
        self.stream
            .read_exact(&mut head)
            .unwrap_or_else(|error| panic!("no frame answered `{text}`: {error}"));
        assert!(
            head[0] == 0x81 && head[1] < 126,
            "`{text}` was answered by a frame this client does not read: {head:?}"
        );
        let mut body = vec![0; usize::from(head[1])];
        self.stream
            .read_exact(&mut body)
            .unwrap_or_else(|error| panic!("the answer to `{text}` was cut off: {error}"));
        String::from_utf8(body).expect("a text frame is UTF-8")
    }
}

/// Writes `text` to `path`, creating any directory it needs.
fn write_file(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the file's directory is created");
    }
    std::fs::write(path, text).unwrap_or_else(|error| {
        panic!("`{}` could not be written: {error}", path.display());
    });
}

/// A program that prints `word` and nothing else.
fn printing(word: &str) -> String {
    format!("<?nvs\necho \"{word}\";\n")
}

/// The entry file is the one file today's resolve-time check has always seen,
/// so this case holds the harness to the half of the rule that is on disk.
#[test]
fn an_edit_to_the_entry_file_reaches_the_next_request_in_production() {
    let server = Server::start(
        "entry",
        &[("nvs.toml", PRODUCTION), ("app.nvs", &printing("before"))],
    );
    server.awaits_body("/", "before");

    server.write("app.nvs", &printing("after"));
    server.awaits_body("/", "after");
}

/// An edit that nests about as high as the parser allows is compiled on a thread
/// of the server, and that thread's stack is large enough for it.
#[test]
fn an_edit_with_a_tall_expression_does_not_end_the_server() {
    let server = Server::start(
        "tall",
        &[("nvs.toml", PRODUCTION), ("app.nvs", &printing("before"))],
    );
    server.awaits_body("/", "before");

    let mut tall = "$a".to_owned();
    for links in (1..13).map(|level| level * 5) {
        tall = format!("({tall}{})", " + 1".repeat(links));
    }
    server.write(
        "app.nvs",
        &format!("<?nvs\nint $a = 0;\nint $x = {tall};\necho $x;\n"),
    );
    server.awaits_body("/", "390");
}

/// A broken entry file fails every request that reaches it, and the fix that
/// follows is served without a restart.
#[test]
fn a_broken_edit_fails_requests_and_its_fix_recovers_them() {
    let server = Server::start(
        "broken",
        &[("nvs.toml", PRODUCTION), ("app.nvs", &printing("good"))],
    );
    server.awaits_body("/", "good");

    server.write("app.nvs", "<?nvs\necho \"broken\"\n");
    let failed = server.awaits("/", "the broken edit failing `/`", |answer| {
        answer.status != 200
    });
    assert!(
        !failed.body.contains("good"),
        "the last good version is never served in place of a broken one: {failed:?}"
    );

    server.write("app.nvs", &printing("fixed"));
    server.awaits_body("/", "fixed");
}

/// An entry file that requires `lib.nvs` and prints nothing itself.
const REQUIRING: &str = "<?nvs\nrequire './lib.nvs';\n";

/// The entry file never changes here, so only a check of the file it requires
/// can bring the edit to a request.
#[test]
fn an_edit_to_a_required_file_reaches_the_next_request() {
    let server = Server::start(
        "required",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", REQUIRING),
            ("lib.nvs", &printing("before")),
        ],
    );
    server.awaits_body("/", "before");

    server.write("lib.nvs", &printing("after"));
    server.awaits_body("/", "after");
}

/// A class reached through `autoload` is a file of the program like any other,
/// though nothing names its path.
#[test]
fn an_edit_to_an_autoloaded_class_reaches_the_next_request() {
    let server = Server::start(
        "autoloaded",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &saying("Word", &["./src"])),
            ("src/Word.nvs", &class("Word", "before")),
        ],
    );
    server.awaits_body("/", "before");

    server.write("src/Word.nvs", &class("Word", "after"));
    server.awaits_body("/", "after");
}

/// A class that no file declares yet fails the program, and writing its file
/// under the `autoload` root is found without a restart. The entry file does not
/// change after the class is named, so only the path the resolution looked for
/// and missed can bring the new file to a request.
#[test]
fn a_new_class_file_under_an_autoload_root_is_found_without_a_restart() {
    let server = Server::start(
        "new-class",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &saying("Word", &["./src"])),
            ("src/Word.nvs", &class("Word", "first")),
        ],
    );
    server.awaits_body("/", "first");

    server.write("app.nvs", &saying("Other", &["./src"]));
    server.awaits("/", "naming a class with no file failing `/`", |answer| {
        answer.status != 200
    });

    server.write("src/Other.nvs", &class("Other", "found"));
    server.awaits_body("/", "found");
}

/// A class file written under the first `autoload` root takes over from the one
/// under the second root. No file the program read has changed, so only the
/// path the resolution probed and missed can bring it to a request.
#[test]
fn a_file_that_shadows_an_autoload_probe_miss_takes_over_without_a_restart() {
    let server = Server::start(
        "shadow",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &saying("Word", &["./src", "./vendor"])),
            ("vendor/Word.nvs", &class("Word", "vendor")),
            ("src/.keep", ""),
        ],
    );
    server.awaits_body("/", "vendor");

    server.write("src/Word.nvs", &class("Word", "src"));
    server.awaits_body("/", "src");
}

/// A module written into a directory under the root that already holds one
/// joins what a class query lists. Nothing names the new class and no file
/// the program read changes, so only the listing of that directory can bring
/// it to a request (`rule:programs/classes`).
#[test]
fn a_new_module_under_a_discovery_directory_joins_classes_without_a_restart() {
    let server = Server::start(
        "discovery",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &querying("")),
            ("src/Said.nvs", SAID),
            ("src/One.nvs", &module("", "One", "one")),
            ("src/Plugins/Two.nvs", &module("\\Plugins", "Two", "two")),
        ],
    );
    server.awaits_body("/", "found:one;two;");

    server.write(
        "src/Plugins/Three.nvs",
        &module("\\Plugins", "Three", "three"),
    );
    server.awaits_body("/", "found:one;three;two;");
}

/// A method added to a class the query already scanned changes what a
/// `hasMethod` query lists. The class's file is under the discovery
/// directory, and the directory's listing of names does not change, so only
/// what the query read from the class can bring the edit to a request.
#[test]
fn a_method_added_under_a_discovery_directory_changes_classes_without_a_restart() {
    let server = Server::start(
        "method-added",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &querying("{ hasMethod: 'extra' }")),
            ("src/Said.nvs", SAID),
            ("src/One.nvs", &module("", "One", "one")),
            ("src/Two.nvs", &module("", "Two", "two")),
        ],
    );
    server.awaits_body("/", "found:");

    server.write(
        "src/Two.nvs",
        "<?nvs\nnamespace App;\nclass Two implements App\\Said { public function say(): string \
         { return 'two'; } public function extra(): int { return 2; } }\n",
    );
    server.awaits_body("/", "found:two;");
}

/// An attribute removed from a class the query already scanned changes what
/// a `withAttribute` query lists, as the method of the case above does.
#[test]
fn an_attribute_removed_under_a_discovery_directory_changes_classes_without_a_restart() {
    let tagged = "<?nvs\nnamespace App;\n#[App\\Tag]\nclass Two implements App\\Said { public \
                  function say(): string { return 'two'; } }\n";
    let server = Server::start(
        "attribute-removed",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", &querying("{ withAttribute: App\\Tag::class }")),
            ("src/Said.nvs", SAID),
            (
                "src/Tag.nvs",
                "<?nvs\nnamespace App;\nattribute Tag on class {}\n",
            ),
            ("src/One.nvs", &module("", "One", "one")),
            ("src/Two.nvs", tagged),
        ],
    );
    server.awaits_body("/", "found:two;");

    server.write("src/Two.nvs", &module("", "Two", "two"));
    server.awaits_body("/", "found:");
}

/// An entry file that maps `App` to `./src` and prints `found:`, then what
/// `say` returns for every class a query of `App\Said` lists, in the query's
/// order. `filters` is the query's options bag, or empty for none.
fn querying(filters: &str) -> String {
    format!(
        "<?nvs\nautoload('./src', {{prefix: 'App', code: true, routes: true, commands: true, \
         tests: true, discoverable: true, links: true}});\necho 'found:';\nforeach \
         (Core\\Program::classes<App\\Said>({filters}) as var $class) {{\n    echo \
         $class->create()->say(), \";\";\n}}\n"
    )
}

/// The file that declares `App\Said`.
const SAID: &str = "<?nvs\nnamespace App;\ninterface Said { public function say(): string; }\n";

/// The file that declares `App<namespace>\<name>`, implementing `App\Said` with
/// a `say` that returns `word`.
fn module(namespace: &str, name: &str, word: &str) -> String {
    format!(
        "<?nvs\nnamespace App{namespace};\nclass {name} implements App\\Said {{ public function say(): string {{ return '{word}'; }} }}\n"
    )
}

/// An entry file that maps `App` to `roots` and prints what `App\<name>::say`
/// returns.
fn saying(name: &str, roots: &[&str]) -> String {
    let roots = roots
        .iter()
        .map(|root| format!("'{root}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "<?nvs\nautoload([{roots}], {{prefix: 'App', code: true, routes: true, commands: true, \
         tests: true, discoverable: true, links: true}});\nvar $it = new App\\{name}();\n\
         echo $it->say();\n"
    )
}

/// The file that declares `App\<name>`, whose `say` returns `word`.
fn class(name: &str, word: &str) -> String {
    format!(
        "<?nvs\nnamespace App;\nclass {name} {{ public function say(): string {{ return '{word}'; }} }}\n"
    )
}

/// A required file that is deleted fails every request that reaches it, and
/// putting it back is served without a restart.
#[test]
fn a_deleted_required_file_fails_the_requests_that_reach_it() {
    let server = Server::start(
        "deleted",
        &[
            ("nvs.toml", PRODUCTION),
            ("app.nvs", REQUIRING),
            ("lib.nvs", &printing("present")),
        ],
    );
    server.awaits_body("/", "present");

    server.remove("lib.nvs");
    let failed = server.awaits("/", "the deletion failing `/`", |answer| {
        answer.status != 200
    });
    assert!(
        !failed.body.contains("present"),
        "the program compiled before the deletion is never served in its place: {failed:?}"
    );

    server.write("lib.nvs", &printing("restored"));
    server.awaits_body("/", "restored");
}

/// A program that prints `word`, and whose every compile writes one warning to
/// standard error: its `/** … */` comment documents nothing. The warning
/// quotes the comment, so `marker` counts the compiles of this version.
fn warned(marker: &str, word: &str) -> String {
    format!(
        "<?nvs\nclass Word {{\n    /** {marker} */\n    public static function say(): string {{ return '{word}'; }}\n}}\necho Word::say();\n"
    )
}

/// Undoing the last edit is answered from the unit compiled before it, so the
/// first version's warning is not written a second time.
#[test]
fn a_reverted_edit_is_answered_from_the_unit_already_compiled() {
    let first = warned("Compiled first.", "first");
    let server = Server::start("reverted", &[("nvs.toml", PRODUCTION), ("app.nvs", &first)]);
    server.awaits_body("/", "first");

    server.write("app.nvs", &warned("Compiled second.", "second"));
    server.awaits_body("/", "second");
    server.awaits_said("Compiled second.");
    let compiled = server.said().matches("Compiled first.").count();
    assert!(
        compiled > 0,
        "the first version compiled without its warning"
    );

    server.write("app.nvs", &first);
    server.awaits_body("/", "first");

    // A third version whose warning comes after anything the revert wrote.
    server.write("app.nvs", &warned("Compiled third.", "third"));
    server.awaits_body("/", "third");
    server.awaits_said("Compiled third.");
    assert_eq!(
        server.said().matches("Compiled first.").count(),
        compiled,
        "the reverted version was compiled again: {}",
        server.said()
    );
}

/// A deployment with a SQLite queue, one worker and a `[[schedule]]` entry that
/// fires every minute, where the queued job and the scheduled script are one
/// file. `max_attempts = 1` moves a job that throws to the dead-letter table at
/// once, so no retry of an older job writes a line after the edit.
const QUEUED: &str = r#"[mode]
default = "production"

[capabilities.script]
spawn = ["jobs/"]

[db.jobs]
driver = "sqlite"
path = "jobs.db"

[queue]
connection = "jobs"
workers = 1
max_attempts = 1

[[schedule]]
name = "nightly"
cron = "* * * * *"
script = "jobs/work.nvs"
scope = "host"
"#;

/// An entry file that pushes one job per request.
const PUSHING: &str = "<?nvs\nCore\\Queue::push(\"jobs/work.nvs\");\necho \"pushed\";\n";

/// A job whose every run throws `ran <word>`. A job that returns writes
/// nothing, and a throw is the one outcome both a worker and a fire report on
/// standard error.
fn throwing(word: &str) -> String {
    format!("<?nvs\nthrow new RuntimeError(\"ran {word}\");\n")
}

/// A queue worker and a scheduled fire resolve their script through the
/// compiler requests use. The first job compiles the script before the edit, so
/// a worker or a fire holding that unit past the edit reports `ran first`.
///
/// The fire comes at the next minute, so this case waits up to a minute more
/// than the others. Only fires written after a job ran the edit are read: until
/// then the edit may not have reached the compiler yet.
#[test]
fn a_queue_job_and_a_scheduled_fire_run_the_edited_code() {
    let server = Server::start_after(
        "queued",
        &[
            ("nvs.toml", QUEUED),
            ("app.nvs", PUSHING),
            ("jobs/work.nvs", &throwing("first")),
        ],
        &["queue", "migrate"],
    );
    server.awaits_body("/", "pushed");
    // The pushed literal is joined to the folder of `app.nvs`, so the worker names the job by
    // its absolute path, with this platform's separator.
    server.awaits_said("work.nvs` threw RuntimeError: ran first");

    // One job per push, pushed until one runs the edit, far slower than
    // `POLL` so the queue never holds more than a few.
    server.write("jobs/work.nvs", &throwing("second"));
    let started = Instant::now();
    while !server
        .said()
        .contains("work.nvs` threw RuntimeError: ran second")
    {
        assert!(
            started.elapsed() <= BOUND,
            "no queued job ran the edit within {BOUND:?}; the server wrote: {}",
            server.said()
        );
        server.awaits_body("/", "pushed");
        thread::sleep(POLL * 10);
    }

    let seen = server.said().len();
    let fired = "the scheduled entry `nightly` threw";
    let started = Instant::now();
    let line = loop {
        let said = server.said();
        if let Some(line) = said[seen..].lines().find(|line| line.contains(fired)) {
            break line.to_owned();
        }
        assert!(
            started.elapsed() <= BOUND + Duration::from_secs(60),
            "the entry did not fire within a minute of the edit; the server wrote: {said}"
        );
        thread::sleep(POLL * 10);
    };
    assert!(
        line.ends_with("ran second"),
        "a fire after a job ran the edit ran the code from before it: {line}"
    );
}

/// A deployment that may open the connection scripts under `sockets/`.
const SOCKETS: &str =
    "[mode]\ndefault = \"production\"\n\n[capabilities.script]\nspawn = [\"sockets/\"]\n";

/// An entry file that turns every request into a WebSocket run by
/// `sockets/echo.nvs`.
const UPGRADING: &str = "<?nvs\nCore\\Socket::upgrade(\"sockets/echo.nvs\");\n";

/// A connection script that answers every frame with `word`.
fn answering(word: &str) -> String {
    format!(
        "<?nvs\nvar $conn = Core\\Socket::current();\nvar $msg = $conn->receive();\nwhile ($msg != \
         null) {{\n    $conn->send(\"{word}\");\n    $msg = $conn->receive();\n}}\n"
    )
}

/// A connection runs the code it was opened with until it closes. A connection
/// opened after the edit runs the edit, and the one opened before it still
/// answers from the old code.
#[test]
fn a_running_websocket_keeps_the_code_it_started_with() {
    let server = Server::start(
        "websocket",
        &[
            ("nvs.toml", SOCKETS),
            ("app.nvs", UPGRADING),
            ("sockets/echo.nvs", &answering("first")),
        ],
    );
    let mut running = server.websocket("/");
    assert_eq!(running.ask("hello"), "first");

    server.write("sockets/echo.nvs", &answering("second"));
    let started = Instant::now();
    loop {
        let answer = server.websocket("/").ask("hello");
        if answer == "second" {
            break;
        }
        assert!(
            started.elapsed() <= BOUND,
            "no new connection ran the edit within {BOUND:?}; the last one answered `{answer}`, \
             and the server wrote: {}",
            server.said()
        );
        thread::sleep(POLL);
    }

    assert_eq!(
        running.ask("hello"),
        "first",
        "a connection opened before the edit changed code while it ran"
    );
}

/// `[opcache]` with a check every 100 milliseconds, and `settle` as written.
fn checking_every_100ms(settle: &str) -> String {
    format!("{PRODUCTION}[opcache]\nrevalidate_freq = \"100ms\"\nsettle = \"{settle}\"\n")
}

/// A request is answered from the unit the path's pointer names and never
/// looks at the file. The background check is the one that looks, and here
/// `settle` holds it back for an hour, so an edit reaches no request at all. A
/// request that looked at the file would compile the edit, and its warning
/// would appear.
#[test]
fn a_request_makes_no_filesystem_call_to_revalidate() {
    let server = Server::start(
        "unlooked",
        &[
            ("nvs.toml", &checking_every_100ms("3600s")),
            ("app.nvs", &warned("Compiled first.", "first")),
        ],
    );
    server.awaits_body("/", "first");

    server.write("app.nvs", &warned("Compiled second.", "second"));
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
        let answer = server.get("/");
        assert_eq!(
            answer.body, "first",
            "a request was answered from the edit that only a look at the file could find"
        );
        thread::sleep(POLL);
    }
    assert!(
        !server.said().contains("Compiled second."),
        "the edit was compiled before the program was quiet for `settle`: {}",
        server.said()
    );
}

/// While the background check compiles an edit, every request is answered by
/// the unit in force. Once one request gets the edit, every later one does.
#[test]
fn a_change_is_compiled_before_it_is_swapped_in() {
    let server = Server::start(
        "swapped",
        &[
            ("nvs.toml", &checking_every_100ms("100ms")),
            ("app.nvs", &warned("Compiled first.", "first")),
        ],
    );
    server.awaits_body("/", "first");

    server.write("app.nvs", &warned("Compiled second.", "second"));
    let started = Instant::now();
    loop {
        let answer = server.get("/");
        assert_eq!(answer.status, 200, "a request met the compile: {answer:?}");
        if answer.body == "second" {
            break;
        }
        assert_eq!(answer.body, "first", "a request got neither version");
        assert!(
            started.elapsed() <= BOUND,
            "the edit was not swapped in within {BOUND:?}; the server wrote: {}",
            server.said()
        );
    }
    for _ in 0..20 {
        assert_eq!(server.get("/").body, "second", "the swap went back");
    }
    assert_eq!(
        server.said().matches("Compiled second.").count(),
        1,
        "the edit was compiled more than once: {}",
        server.said()
    );
}

/// An edit reaches a server that gets no request at all: the background check
/// compiles it, and the test sends no request until the compile's warning is
/// written. The case checks that order of events. When the check runs is the
/// watch thread's timed waits, which macOS ends late by up to three times
/// their length, so no bound measured in the run explains it. That the next
/// check is timed to `settle` is
/// `script::tests::a_change_is_held_back_until_the_program_is_quiet_for_settle`'s,
/// and `awaits_said`'s bound is only a hang guard.
#[test]
fn an_idle_server_takes_an_edit_without_a_request() {
    let server = Server::start(
        "idle",
        &[
            ("nvs.toml", &checking_every_100ms("200ms")),
            ("app.nvs", &warned("Compiled first.", "first")),
        ],
    );
    server.awaits_body("/", "first");

    server.write("app.nvs", &warned("Compiled second.", "second"));
    server.awaits_said("Compiled second.");

    server.awaits_body("/", "second");
    assert_eq!(
        server.said().matches("Compiled second.").count(),
        1,
        "a request compiled the edit a second time: {}",
        server.said()
    );
}

/// An entry file that requires `heavy.nvs` and `lib.nvs`, then prints a space
/// and `word`. Like [`warned`], each compile of it writes one warning that
/// quotes `marker`.
fn requiring_lib(marker: &str, word: &str) -> String {
    format!(
        "<?nvs\nrequire './heavy.nvs';\nrequire './lib.nvs';\nclass Word {{\n    /** {marker} */\n    public static function say(): string {{ return ' {word}'; }}\n}}\necho Word::say();\n"
    )
}

/// A file with many small functions and nothing else. Compiling it takes
/// seconds on a debug build, and most of that time comes after the warnings
/// are written.
fn heavy() -> String {
    let mut text = String::from("<?nvs\nclass Heavy {\n");
    for i in 0..2000 {
        text.push_str(&format!(
            "    public static function f{i}(int $x): int {{ int $y = $x * {i} + 3; if ($y > 10) {{ $y = $y - {i}; }} return $y + {i}; }}\n"
        ));
    }
    text.push_str("}\n");
    text
}

/// A program is copied in two steps, and the pause between them is shorter
/// than `settle`. The program is compiled once, from both new files, and no
/// request gets the new entry file with the old `lib.nvs`.
#[test]
fn a_copy_that_pauses_less_than_settle_is_compiled_once_from_the_finished_tree() {
    let server = Server::start(
        "paused",
        &[
            ("nvs.toml", &checking_every_100ms("1s")),
            ("app.nvs", &requiring_lib("Compiled first.", "first")),
            ("heavy.nvs", "<?nvs\n"),
            ("lib.nvs", &printing("one")),
        ],
    );
    server.awaits_body("/", "one first");

    server.write("app.nvs", &requiring_lib("Compiled second.", "second"));
    thread::sleep(Duration::from_millis(300));
    server.write("lib.nvs", &printing("two"));
    let started = Instant::now();
    loop {
        let answer = server.get("/");
        if answer.body == "two second" {
            break;
        }
        assert_eq!(answer.body, "one first", "a request got half of the copy");
        assert!(
            started.elapsed() <= BOUND,
            "the copy was not swapped in within {BOUND:?}; the server wrote: {}",
            server.said()
        );
        thread::sleep(POLL);
    }
    assert_eq!(
        server.said().matches("Compiled second.").count(),
        1,
        "the copy was compiled more than once: {}",
        server.said()
    );
}

/// `lib.nvs` is written while the background check compiles a new entry file,
/// after the compile has read the old `lib.nvs`. That compile is thrown away,
/// and the next one reads both new files. No request gets the new entry file
/// with the old `lib.nvs`.
///
/// `heavy.nvs` makes the compile slow, and the warning tells this case when
/// the compile has read every file. `file_cache` is off, so no earlier run can
/// make the compile fast.
///
/// Each of the two waits has a bound of its own. The first is [`BOUND`], from
/// the write of `app.nvs` to its warning. The second is
/// [`after_two_compiles`], from the write of `lib.nvs` to its answer, because
/// it covers the rest of the compile that is thrown away and the whole of the
/// next one.
#[test]
fn a_file_that_changes_during_a_compile_discards_that_compile() {
    let config = format!("{}file_cache = false\n", checking_every_100ms("100ms"));
    let booting = Instant::now();
    let server = Server::start(
        "moved",
        &[
            ("nvs.toml", &config),
            ("app.nvs", &requiring_lib("Compiled first.", "first")),
            ("heavy.nvs", &heavy()),
            ("lib.nvs", &printing("one")),
        ],
    );
    server.awaits_body("/", "one first");
    let bound = after_two_compiles(booting.elapsed());

    server.write("app.nvs", &requiring_lib("Compiled second.", "second"));
    let started = Instant::now();
    while !server.said().contains("Compiled second.") {
        assert!(
            started.elapsed() <= BOUND,
            "the edit was not compiled within {BOUND:?}; the server wrote: {}",
            server.said()
        );
        thread::sleep(Duration::from_millis(1));
    }
    server.write("lib.nvs", &printing("two"));
    let written = Instant::now();
    loop {
        let answer = server.get("/");
        if answer.body == "two second" {
            break;
        }
        assert_eq!(
            answer.body, "one first",
            "a request got the compile that `lib.nvs` moved under"
        );
        assert!(
            written.elapsed() <= bound,
            "the edit was not swapped in within {bound:?}; the server wrote: {}",
            server.said()
        );
        thread::sleep(POLL);
    }
    assert_eq!(
        server.said().matches("Compiled second.").count(),
        2,
        "the edit was not compiled once more after `lib.nvs` moved: {}",
        server.said()
    );
}

/// The server runs `current/app.nvs`, and `current` is a link to the release
/// in `a`. `a/app.nvs` is edited, and while the background check compiles
/// that edit, `current` is switched to the release in `b`. That compile read
/// release `a`, so it is thrown away, and the next one reads release `b`. No
/// request gets the edit to release `a`.
///
/// `b/app.nvs` is the same text as the edit, and `b/lib.nvs` has the size and
/// modification time of `a/lib.nvs`. So through the link, no file looks
/// different after the switch. Only the real path of `current/app.nvs` is
/// different.
///
/// The wait after the switch has [`after_two_compiles`] as its bound, because
/// it covers the rest of the compile that is thrown away and the whole of the
/// next one.
#[test]
fn a_link_switch_during_a_compile_never_builds_a_program_from_both_releases() {
    let config = format!("{}file_cache = false\n", checking_every_100ms("100ms"));
    let edited = requiring_lib("Compiled second.", "second");
    let booting = Instant::now();
    let server = Server::serving(
        "linked",
        &[
            ("nvs.toml", &config),
            ("a/app.nvs", &requiring_lib("Compiled first.", "first")),
            ("a/heavy.nvs", &heavy()),
            ("a/lib.nvs", &printing("one")),
            ("b/app.nvs", &edited),
            ("b/heavy.nvs", &heavy()),
            ("b/lib.nvs", &printing("two")),
        ],
        &[("current", "a")],
        "current/app.nvs",
    );
    let stamp = std::fs::metadata(server.dir.join("a/lib.nvs"))
        .and_then(|meta| meta.modified())
        .expect("`a/lib.nvs` has a modification time");
    std::fs::File::options()
        .write(true)
        .open(server.dir.join("b/lib.nvs"))
        .and_then(|file| file.set_modified(stamp))
        .expect("`b/lib.nvs` takes the modification time of `a/lib.nvs`");
    server.awaits_body("/", "one first");
    let bound = after_two_compiles(booting.elapsed());

    server.write("a/app.nvs", &edited);
    server.awaits_said("Compiled second.");
    point(&server.dir.join("current"), &server.dir.join("b"));
    let started = Instant::now();
    loop {
        let answer = server.get("/");
        if answer.body == "two second" {
            break;
        }
        assert_eq!(
            answer.body, "one first",
            "a request got the compile that the link switch moved under"
        );
        assert!(
            started.elapsed() <= bound,
            "release `b` was not swapped in within {bound:?}; the server wrote: {}",
            server.said()
        );
        thread::sleep(POLL);
    }
}

/// Makes the link `link` point at the directory `target`, replacing any link
/// already there. On Unix it is a symlink, renamed over the old one in one
/// step. On Windows it is a junction, which needs no privilege, and the old one
/// is removed first.
fn point(link: &Path, target: &Path) {
    #[cfg(unix)]
    {
        let fresh = link.with_extension("next");
        let _ = std::fs::remove_file(&fresh);
        std::os::unix::fs::symlink(target, &fresh).expect("the new link is made");
        std::fs::rename(&fresh, link).expect("the new link replaces the old one");
    }
    #[cfg(windows)]
    {
        if link.exists() {
            std::fs::remove_dir(link).expect("the old junction is removed");
        }
        // `cmd` reads a `/` inside a path as the start of an option, and the target directory
        // may come with forward slashes, so both paths are rebuilt with `\` alone.
        let native = |path: &Path| path.components().collect::<std::path::PathBuf>();
        let made = nvs_repo::spawn("cmd", &[])
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(native(link))
            .arg(native(target))
            .stdout(Stdio::null())
            .output()
            .expect("`cmd` starts");
        assert!(
            made.status.success(),
            "the junction was not made: {}",
            String::from_utf8_lossy(&made.stderr)
        );
    }
}

/// A configuration that checks every 100ms, serves out of `www`, mounts every
/// `www/<name>/index.nvs` at `/<name>`, and writes `more` after that.
fn scanning(more: &str) -> String {
    format!(
        "{}[server]\nroot = \"www\"\n\n[[server.mount]]\nscan = \"*/index.nvs\"\n\
         prefix = \"/{{1}}\"\n{more}",
        checking_every_100ms("100ms")
    )
}

/// A module deployed under the scan after boot is served at its prefix, and the
/// module that was there already still is.
#[test]
fn a_new_module_under_a_mount_scan_is_served_without_a_restart() {
    let server = Server::mounting(
        "scan-new",
        &[
            ("nvs.toml", &scanning("")),
            ("www/blog/index.nvs", &printing("blog")),
        ],
    );
    server.awaits_body("/blog", "blog");
    assert_eq!(
        server.get("/shop").status,
        404,
        "no module is at `/shop` yet"
    );

    server.write("www/shop/index.nvs", &printing("shop"));
    server.awaits_body("/shop", "shop");
    server.awaits_body("/blog", "blog");
}

/// A module whose entry file is removed answers `404`, and the other module is
/// still served.
#[test]
fn a_removed_module_under_a_mount_scan_answers_404() {
    let server = Server::mounting(
        "scan-gone",
        &[
            ("nvs.toml", &scanning("")),
            ("www/blog/index.nvs", &printing("blog")),
            ("www/shop/index.nvs", &printing("shop")),
        ],
    );
    server.awaits_body("/shop", "shop");

    server.remove("www/shop/index.nvs");
    server.awaits("/shop", "`/shop` answering 404", |answer| {
        answer.status == 404
    });
    server.awaits_body("/blog", "blog");
}

/// A module deployed under the scan that does not compile fails the requests
/// for its own prefix, and the other module is still served. Its fix is served
/// without a restart.
#[test]
fn a_new_scanned_module_that_does_not_compile_fails_only_its_own_requests() {
    let server = Server::mounting(
        "scan-broken",
        &[
            ("nvs.toml", &scanning("")),
            ("www/blog/index.nvs", &printing("blog")),
        ],
    );
    server.awaits_body("/blog", "blog");

    server.write("www/shop/index.nvs", "<?nvs\necho \"broken\"\n");
    server.awaits("/shop", "the broken module failing `/shop`", |answer| {
        answer.status >= 500
    });
    server.awaits_body("/blog", "blog");

    server.write("www/shop/index.nvs", &printing("fixed"));
    server.awaits_body("/shop", "fixed");
}

/// A module under the scan that does not compile at start does not stop the
/// start: the other module is served, the broken one's requests fail, and the
/// log names it. Its fix is served without a restart.
#[test]
fn a_scanned_module_that_does_not_compile_at_start_fails_only_its_own_requests() {
    let server = Server::mounting(
        "scan-broken-at-start",
        &[
            ("nvs.toml", &scanning("")),
            ("www/blog/index.nvs", &printing("blog")),
            ("www/shop/index.nvs", "<?nvs\necho \"broken\"\n"),
        ],
    );
    server.awaits_body("/blog", "blog");
    server.awaits("/shop", "the broken module failing `/shop`", |answer| {
        answer.status == 500
    });
    let said = server.said();
    assert!(
        said.contains("the mount at `/shop`") && said.contains("which did not compile at start"),
        "the log does not name the mount that did not compile: {said}"
    );

    server.write("www/shop/index.nvs", &printing("fixed"));
    server.awaits_body("/shop", "fixed");
    server.awaits_body("/blog", "blog");
}

/// A start whose every mount fails to compile is refused, so a server with
/// nothing to serve exits rather than listening.
#[test]
fn a_start_where_no_mount_compiles_is_refused() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("live-edit-none-compiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_file(&dir.join("nvs.toml"), &scanning(""));
    write_file(&dir.join("www/shop/index.nvs"), "<?nvs\necho \"broken\"\n");
    let data = nvs_repo::scratch_private("nvsdata");
    let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["serve", "--listen", "127.0.0.1:0"])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    let _ = std::fs::remove_dir_all(&dir);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success(), "the start succeeded: {said}");
    assert!(
        said.contains("no mount compiled"),
        "the refusal does not say why: {said}"
    );
}

/// A mount that names its entry file answers `404` while that file is gone,
/// and is served again once the file is back.
#[test]
fn an_explicit_mount_entry_that_appears_is_served_without_a_restart() {
    let server = Server::mounting(
        "explicit",
        &[
            (
                "nvs.toml",
                &scanning("\n[[server.mount]]\nprefix = \"/admin\"\nentry = \"admin/app.nvs\"\n"),
            ),
            ("www/blog/index.nvs", &printing("blog")),
            ("www/admin/app.nvs", &printing("admin")),
        ],
    );
    server.awaits_body("/admin", "admin");

    server.remove("www/admin/app.nvs");
    server.awaits("/admin", "`/admin` answering 404", |answer| {
        answer.status == 404
    });

    server.write("www/admin/app.nvs", &printing("back"));
    server.awaits_body("/admin", "back");
    server.awaits_body("/blog", "blog");
}
