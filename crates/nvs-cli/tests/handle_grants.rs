//! `rule:security/no-runtime-grant`: an isolate that was started with fewer grants stays without
//! them, also where its parent passes it an object that a granted member returned.
//!
//! `Core\Cache\Store` and `Core\Http\Target` are such objects. Each crosses into a child as a copy,
//! and a member that takes one reaches the network. So the peer here is a loopback one of the
//! case's own, which keeps what it reads. A command or a connection that arrived is the failure,
//! whatever the child printed.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use parking_lot::Mutex;

/// A shared store that has no entry. It answers `$-1` to a `GET`, `:0` to a `DEL` and `+OK` to every
/// other command.
struct Store {
    addr: SocketAddr,
    commands: Arc<Mutex<Vec<String>>>,
}

impl Store {
    /// Binds a free port and answers every connection on a thread of its own.
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let addr = listener
            .local_addr()
            .expect("a bound socket has an address");
        let commands = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&commands);
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let kept = Arc::clone(&kept);
                thread::spawn(move || answered(stream, &kept));
            }
        });
        Self { addr, commands }
    }
}

/// Reads commands from `stream` until it closes, answers each, and keeps its name in `kept`
/// before the answer goes out.
fn answered(stream: TcpStream, kept: &Mutex<Vec<String>>) {
    /// The number after `marker` on one line, or `None` at the end of the stream.
    fn counted(reader: &mut impl BufRead, marker: char) -> Option<usize> {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        line.trim_end().strip_prefix(marker)?.parse().ok()
    }

    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    while let Some(count) = counted(&mut reader, '*') {
        let mut name = None;
        for _ in 0..count {
            let Some(length) = counted(&mut reader, '$') else {
                return;
            };
            let mut part = vec![0; length + 2];
            if reader.read_exact(&mut part).is_err() {
                return;
            }
            part.truncate(length);
            name.get_or_insert_with(|| String::from_utf8_lossy(&part).to_uppercase());
        }
        let name = name.unwrap_or_default();
        let reply: &[u8] = match name.as_str() {
            "GET" => b"$-1\r\n",
            "DEL" => b":0\r\n",
            _ => b"+OK\r\n",
        };
        kept.lock().push(name);
        if writer.write_all(reply).is_err() {
            return;
        }
    }
}

/// The child: it calls each member of the store it was given, and prints what each one did.
const CHILD: &str = r#"<?nvs
var $cache = Core\Script::arguments() as Core\Cache\Store;
array<secret bytes> $ring = [Core\Crypto::generateKey()];
try {
    $cache->get("a");
    echo "get done\n";
} catch (Throwable $error) {
    echo "get: ", $error->message, "\n";
}
try {
    $cache->put("a", "text");
    echo "put done\n";
} catch (Throwable $error) {
    echo "put: ", $error->message, "\n";
}
try {
    $cache->forget("a");
    echo "forget done\n";
} catch (Throwable $error) {
    echo "forget: ", $error->message, "\n";
}
try {
    $cache->getSecret("a", $ring);
    echo "getSecret done\n";
} catch (Throwable $error) {
    echo "getSecret: ", $error->message, "\n";
}
try {
    $cache->putSecret("a", "text", 1m, $ring);
    echo "putSecret done\n";
} catch (Throwable $error) {
    echo "putSecret: ", $error->message, "\n";
}
"#;

/// Runs a parent that opens the shared store and passes it to [`CHILD`], which has only the
/// capabilities `grants` lists. Returns what the run printed and the commands the store read.
fn child_with(case: &str, grants: &str) -> (String, Vec<String>) {
    let dir = nvs_repo::scratch_private(&format!("handle-grants-{case}"));
    let store = Store::start();
    let settings = format!(
        "[capabilities]\ncache.shared = true\nscript.spawn = true\nfs.read = [\".\"]\n\n\
         [cache.shared]\nurl = \"redis://{}\"\n",
        store.addr
    );
    let parent = format!(
        "<?nvs\nvar $cache = Core\\Cache::shared();\n\
         var $ran = await spawn script \"child.nvs\" with(arguments: $cache, grants: {grants}, \
         output: \"capture\");\necho $ran->output;\n"
    );
    let out = run(&dir, &settings, &parent, CHILD);
    let commands = store.commands.lock().clone();
    (out, commands)
}

/// Runs `parent` as `main.nvs` beside `child` as `child.nvs`, and returns what it printed.
fn run(dir: &Path, settings: &str, parent: &str, child: &str) -> String {
    fs::write(dir.join("nvs.toml"), settings).expect("the settings file is written");
    fs::write(dir.join("main.nvs"), parent).expect("the program is written");
    fs::write(dir.join("child.nvs"), child).expect("the child is written");
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .arg("run")
        .arg("main.nvs")
        .current_dir(dir)
        .env_remove("NOVIS_NO_INIT")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A child without `cache.shared` that receives its parent's shared store reaches no store with
/// it: each member throws the refusal that names the capability.
#[test]
fn a_store_passed_to_a_child_without_the_grant_reaches_no_store() {
    let (out, commands) = child_with("without", "[\"fs.read\"]");
    for member in ["get", "put", "forget", "getSecret", "putSecret"] {
        assert!(
            out.lines()
                .any(|line| line.starts_with(&format!("{member}: "))
                    && line.contains("needs the capability `cache.shared`")),
            "`{member}` was not refused; the store read {commands:?} and the run printed:\n{out}"
        );
    }
    assert!(
        commands.is_empty(),
        "the child sent commands to the store: {commands:?}\n{out}"
    );
}

/// The same child with the grant uses the store, so the refusal above is about the grant alone.
#[test]
fn a_store_passed_to_a_child_with_the_grant_works() {
    let (out, commands) = child_with("with", "[\"cache.shared\"]");
    for member in ["get", "put", "forget", "getSecret", "putSecret"] {
        assert!(
            out.contains(&format!("{member} done")),
            "{commands:?}\n{out}"
        );
    }
}

/// Runs a parent that checks a URL of a loopback server and passes the target to a child, which has
/// only the capabilities `grants` lists and calls `Core\Http\Client::get` and `openStream` with it.
/// Returns what the run printed and how many connections the server accepted.
fn fetched_with(case: &str, grants: &str) -> (String, usize) {
    let dir = nvs_repo::scratch_private(&format!("handle-grants-{case}"));
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
    let addr = listener
        .local_addr()
        .expect("a bound socket has an address");
    let accepted = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&accepted);
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            counting.fetch_add(1, Ordering::SeqCst);
            thread::spawn(move || greeted(stream));
        }
    });
    let settings = "[capabilities]\nscript.spawn = true\nfs.read = [\".\"]\n\n\
                    [capabilities.net]\nconnect = [\"127.0.0.1\"]\ninternal = [\"127.0.0.1\"]\n";
    let parent = format!(
        "<?nvs\nvar $target = Core\\Http::allowUrl(\"http://{addr}/\");\n\
         var $ran = await spawn script \"child.nvs\" with(arguments: $target, grants: {grants}, \
         output: \"capture\");\necho $ran->output;\n"
    );
    let child = r#"<?nvs
var $target = Core\Script::arguments() as Core\Http\Target;
try {
    int $status = Core\Http\Client::get($target)->status();
    echo "get done ", $status, "\n";
} catch (Throwable $error) {
    echo "get: ", $error->message, "\n";
}
try {
    int $opened = Core\Http\Client::openStream(Core\Http\Method::Get, $target)->status();
    echo "openStream done ", $opened, "\n";
} catch (Throwable $error) {
    echo "openStream: ", $error->message, "\n";
}
"#;
    let out = run(&dir, settings, &parent, child);
    (out, accepted.load(Ordering::SeqCst))
}

/// Reads one request's head from `stream` and answers it with an empty `200`.
fn greeted(mut stream: TcpStream) {
    let Ok(reading) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(reading).lines().map_while(Result::ok) {
        if line.is_empty() {
            break;
        }
    }
    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
}

/// A child without `net.connect` that receives a target its parent checked connects to nothing.
#[test]
fn a_target_passed_to_a_child_without_the_grant_connects_to_nothing() {
    let (out, accepted) = fetched_with("target-without", "[\"fs.read\"]");
    assert_eq!(accepted, 0, "the child reached the server:\n{out}");
    for member in ["get", "openStream"] {
        assert!(
            out.lines()
                .any(|line| line.starts_with(&format!("{member}: "))
                    && line.contains("needs the capability `net.connect`")),
            "`{member}` was not refused:\n{out}"
        );
    }
}

/// The same child with the grant reaches the server, so the refusal above is about the grant alone.
#[test]
fn a_target_passed_to_a_child_with_the_grant_works() {
    let (out, accepted) = fetched_with("target-with", "[\"net.connect\"]");
    assert_eq!(accepted, 2, "{out}");
    for member in ["get", "openStream"] {
        assert!(out.contains(&format!("{member} done 200")), "{out}");
    }
}
