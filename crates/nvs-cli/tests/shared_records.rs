//! The editor and `nvs check` share a file's record in the data folder's store
//! (`rule:ide/one-change-graph-answers-every-caller`). The editor writes the
//! record of each file a settle checked whose text is the file on disk, once the
//! settle's diagnostics are published, and writes none for an unsaved buffer.
//!
//! Every test starts the built binary as an editor does, through `lsp_client`,
//! and runs `nvs check --count` on the same data folder. The proof is the
//! `checked=` count, never a clock (`rule:programs/less-work-is-taken`). A
//! `shutdown` request is answered only after the turn that published, so its
//! answer shows the record is written. Nothing waits on time.

mod lsp_client;

use std::path::Path;
use std::process::{Command, Output, Stdio};

use lsp_client::Client;
use nvs_test::temp::TempDir;
use serde_json::json;

/// A class on disk, which [`APP`] requires.
const LIB: &str = "<?nvs\nclass Counter {\n    public static function value(): int {\n        \
                   return 3;\n    }\n}\n";

/// The program: it prints [`LIB`]'s value.
const APP: &str = "<?nvs\nrequire './lib.nvs';\n\necho Counter::value(), \"\\n\";\n";

/// [`APP`] as a buffer edited after the last save.
const EDITED: &str = "<?nvs\nrequire './lib.nvs';\n\necho Counter::value() + 1, \"\\n\";\n";

/// A workspace of [`LIB`] and [`APP`], and a data folder of its own.
fn workspace(name: &str) -> (TempDir, TempDir) {
    let dir = TempDir::new(nvs_repo::scratch(&format!("shared-records-{name}")));
    dir.write("lib.nvs", LIB);
    dir.write("app.nvs", APP);
    let data = TempDir::new(nvs_repo::scratch_private(&format!(
        "shared-records-data-{name}"
    )));
    (dir, data)
}

/// The URI of `name` in `dir`.
fn uri(dir: &TempDir, name: &str) -> String {
    nvs_lsp::uri_of(&dir.at(name))
        .expect("a scratch path is UTF-8")
        .as_str()
        .to_owned()
}

/// Starts `nvs lsp` on `dir` with `data` as its data folder. Each edit is
/// analysed at once, and each message's work is logged.
fn started(dir: &TempDir, data: &Path) -> Client {
    let mut client = Client::start(&[], data, false);
    client.initialize(
        dir.root(),
        json!({ "lsp": { "debounce": 0 }, "count": { "work": true } }),
    );
    client
}

/// Opens `app.nvs` with `text`, and waits for its diagnostics.
fn open_app(client: &mut Client, dir: &TempDir, text: &str) {
    let app = uri(dir, "app.nvs");
    client.open(&app, text);
    client.wait_for(|message| {
        message["method"] == "textDocument/publishDiagnostics" && message["params"]["uri"] == app
    });
}

/// Asks the server to shut down, waits for the answer, and stops it. The
/// answer comes after every turn before it, the settle's write included.
fn stop(mut client: Client) {
    client.call("shutdown", json!(null));
    client.notify("exit", json!(null));
    client.wait_exit();
}

/// `nvs check --count app.nvs` in `dir` with `data` as its data folder, which
/// must pass. Returns its `checked=` count.
fn checked(dir: &TempDir, data: &Path) -> u64 {
    let out: Output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data)
        .args(["check", "--count", "app.nvs"])
        .current_dir(dir.root())
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    count(
        stderr
            .lines()
            .find_map(|line| line.strip_prefix("compile: "))
            .unwrap_or_else(|| panic!("a `compile:` line on stderr: {stderr}")),
    )
}

/// The first `checked=` count in `text`.
fn count(text: &str) -> u64 {
    let start = text.find("checked=").expect("the line names the count") + "checked=".len();
    text[start..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("`checked` is a whole number: {text}"))
}

/// `nvs check` after the editor settled a saved file checks no file: the
/// editor wrote the record of every file of the program.
#[test]
fn a_check_after_the_editor_settled_a_saved_file_checks_no_file() {
    let (dir, data) = workspace("saved");
    let mut client = started(&dir, data.root());
    open_app(&mut client, &dir, APP);
    stop(client);
    assert_eq!(
        checked(&dir, data.root()),
        0,
        "every record is the editor's"
    );
}

/// The editor writes no record of a buffer whose text is not on disk. Once
/// that text is saved, `nvs check` finds no record of it and checks it.
#[test]
fn the_editor_writes_no_record_of_an_unsaved_buffer() {
    let (dir, data) = workspace("unsaved");
    let mut client = started(&dir, data.root());
    open_app(&mut client, &dir, EDITED);
    stop(client);
    dir.write("app.nvs", EDITED);
    assert_eq!(
        checked(&dir, data.root()),
        1,
        "the edited file has no record, and the library has one"
    );
}

/// The editor reads the records `nvs check` wrote: opening a file it checked
/// checks no file.
#[test]
fn the_editor_reads_a_record_nvs_check_wrote() {
    let (dir, data) = workspace("read");
    assert_eq!(
        checked(&dir, data.root()),
        2,
        "a cold check checks both files"
    );
    let mut client = started(&dir, data.root());
    open_app(&mut client, &dir, APP);
    let line = client.wait_log("message work: textDocument/didOpen;");
    let text = line.json["params"]["message"]
        .as_str()
        .expect("a log line has a message");
    let thread = text
        .split("; thread ")
        .nth(1)
        .expect("the line has a thread part");
    assert_eq!(count(thread), 0, "the open checks no file: {text}");
    stop(client);
}
