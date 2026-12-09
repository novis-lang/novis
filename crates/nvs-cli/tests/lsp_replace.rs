//! `nvs lsp`'s front replaces its analysis child at the long idle after editor
//! work, over its ceiling at rest and after a crash, and never in a loop
//! (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
//!
//! Every test starts the built binary and drives it as an editor does, through
//! `lsp_client`. The idle clock moves with `nvs/idle`, a crash is the child's
//! debug-build `nvs/test/crash` request, and a small ceiling is the debug-build
//! `initializationOptions.test.ceiling`. Nothing waits on time: each step waits
//! for the message that shows it happened.

mod lsp_client;

use lsp_client::{Client, Received};
use nvs_test::temp::TempDir;
use serde_json::{Value, json};

/// A class on disk.
const LIB: &str = "<?nvs\nclass Counter {\n    public int $count = 0;\n    \
                   public function bump(): int {\n        return $this->count;\n    }\n}\n";

/// How the line starts that a child logs at each rest when `count.work` is on.
const RESTED: &str = "at rest: freed memory returned";

/// `ContentModified`.
const CONTENT_MODIFIED: i64 = -32801;

/// `RequestFailed`.
const REQUEST_FAILED: i64 = -32803;

/// The settings every test starts with: the whole workspace, and no wait
/// before an edit is checked.
fn options() -> Value {
    json!({ "check": { "scope": "workspace" }, "lsp": { "debounce": 0 } })
}

/// [`options`] with a one-byte ceiling, which every heap is over, and a log
/// line at each rest.
fn tiny_ceiling() -> Value {
    json!({
        "check": { "scope": "workspace" },
        "lsp": { "debounce": 0 },
        "count": { "work": true },
        "test": { "ceiling": 1 },
    })
}

/// [`options`] with a log line of each message's work and each rest.
fn counting() -> Value {
    json!({
        "check": { "scope": "workspace" },
        "lsp": { "debounce": 0 },
        "count": { "work": true },
    })
}

/// A file that uses [`LIB`]'s class.
const USER: &str = "<?nvs\nfunction total(Counter $counter): int {\n    \
                    return $counter->bump();\n}\n";

/// The `parsed=` and `checked=` counts of an `index work:` log line.
fn index_counts(line: &Received) -> (u64, u64) {
    counts(
        line.json["params"]["message"]
            .as_str()
            .expect("a log line has a message"),
    )
}

/// The `thread` counts of the last `didOpen`'s work line: the files the open
/// document's own analysis parsed and checked.
fn open_counts(client: &Client) -> (u64, u64) {
    let line = client
        .seen_method("window/logMessage")
        .into_iter()
        .filter_map(|message| message["params"]["message"].as_str())
        .rfind(|text| text.starts_with("message work: textDocument/didOpen;"))
        .expect("the `didOpen` has a work line");
    counts(
        line.split("; thread ")
            .nth(1)
            .expect("the line has a thread part"),
    )
}

/// The first `parsed=` and `checked=` counts in `text`.
fn counts(text: &str) -> (u64, u64) {
    let count = |name: &str| {
        let start = text.find(name).expect("the line names the count") + name.len();
        text[start..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|digits| digits.parse().ok())
            .expect("a count is a whole number")
    };
    (count("parsed="), count("checked="))
}

/// The bytes of the front's [`nvs_lsp::front::AT_REST`] line.
fn front_live(line: &Received) -> i64 {
    let text = line.json["params"]["message"]
        .as_str()
        .expect("a log line has a message");
    let rest = text
        .split(nvs_lsp::front::AT_REST)
        .nth(1)
        .expect("the line has the prefix");
    rest.split(';')
        .next()
        .and_then(|bytes| bytes.parse().ok())
        .expect("the live heap is a whole number")
}

/// A workspace of [`LIB`], with its data folder inside it.
fn workspace(name: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-replace-{name}")));
    dir.write("lib.nvs", LIB);
    dir
}

/// The URI of `lib.nvs` in `dir`.
fn lib(dir: &TempDir) -> String {
    nvs_lsp::uri_of(&dir.at("lib.nvs"))
        .expect("a scratch path is UTF-8")
        .as_str()
        .to_owned()
}

/// Starts `nvs lsp` on `dir` with `options`, and waits until the first
/// child's index is built.
fn started(dir: &TempDir, options: Value) -> Client {
    let mut client = Client::start(&[], &dir.at(".nvsdata"), false);
    client.initialize(dir.root(), options);
    client.wait_progress_end("nvs/indexing/1.1");
    client
}

/// Sends a whole-text `didChange` of `uri` at `version`.
fn change(client: &mut Client, uri: &str, version: i64) {
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [{ "text": format!("{LIB}// {version}\n") }],
        }),
    );
}

/// Moves the child's idle clock past its long idle.
fn long_idle(client: &mut Client) {
    client.notify("nvs/idle", json!({ "seconds": 700 }));
}

/// The text of the log line that says the front started `generation`.
fn replaced(client: &mut Client, generation: u64) -> String {
    client.wait_log(&format!("It is generation {generation}."));
    client
        .seen
        .last()
        .and_then(|line| line.json["params"]["message"].as_str())
        .expect("a log line has a message")
        .to_owned()
}

/// Whether any message so far is the log line of `generation`.
fn saw_generation(client: &Client, generation: u64) -> bool {
    let line = format!("It is generation {generation}.");
    client
        .seen_method("window/logMessage")
        .iter()
        .any(|message| {
            message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains(&line))
        })
}

/// Asks for `uri`'s symbols, and returns the answer whole.
fn symbols(client: &mut Client, uri: &str) -> Value {
    client
        .call(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": uri } }),
        )
        .json
}

/// The error code of an answer, when it is an error.
fn code(answer: &Value) -> Option<i64> {
    answer["error"]["code"].as_i64()
}

#[test]
fn the_long_idle_replaces_a_child_after_editor_work() {
    let dir = workspace("idle-work");
    let mut client = started(&dir, options());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    long_idle(&mut client);
    let line = replaced(&mut client, 2);
    assert!(line.contains("idle for 10 minutes"), "{line}");
    // The new child answers from the replayed document.
    client.wait_progress_end("nvs/indexing/2.1");
    let answer = symbols(&mut client, &uri);
    assert!(answer["result"].is_array(), "{answer}");
}

#[test]
fn a_long_idle_with_no_editor_work_replaces_nothing() {
    let dir = workspace("idle-quiet");
    let mut client = started(&dir, options());
    // A child that only started is kept.
    long_idle(&mut client);
    client.wait_log("keeps running");
    // Editor work, then the long idle, replaces it once. The new child's own
    // long idle comes after no editor work, so it is kept: no loop.
    let uri = lib(&dir);
    client.open(&uri, LIB);
    long_idle(&mut client);
    replaced(&mut client, 2);
    client.wait_progress_end("nvs/indexing/2.1");
    long_idle(&mut client);
    client.wait_log("keeps running");
    symbols(&mut client, &uri);
    assert!(!saw_generation(&client, 3), "{:?}", client.seen);
}

#[test]
fn a_child_over_its_ceiling_at_rest_is_replaced_when_no_request_waits() {
    let dir = workspace("ceiling");
    let mut client = started(&dir, tiny_ceiling());
    // A child rests only after work. The first rest sets the baseline, and
    // the rest after the next work is over the one-byte ceiling.
    let uri = lib(&dir);
    client.open(&uri, LIB);
    client.wait_log(RESTED);
    change(&mut client, &uri, 2);
    let line = replaced(&mut client, 2);
    assert!(line.contains("over its limit of 1 bytes"), "{line}");
    assert!(line.contains("Its live heap was"), "{line}");
}

#[test]
fn the_ceiling_is_not_read_before_the_first_rest() {
    let dir = workspace("ceiling-first");
    let mut client = started(&dir, tiny_ceiling());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    client.wait_log(RESTED);
    // A replacement at that rest would log its line before the front sent
    // this request to the new child, so before this answer.
    let answer = symbols(&mut client, &uri);
    assert!(code(&answer).is_none(), "{answer}");
    assert!(!saw_generation(&client, 2), "{:?}", client.seen);
}

#[test]
fn a_third_ceiling_replacement_in_an_hour_is_not_done_and_is_logged() {
    let dir = workspace("ceiling-bound");
    let mut client = started(&dir, tiny_ceiling());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    client.wait_log(RESTED);
    change(&mut client, &uri, 2);
    replaced(&mut client, 2);
    // Each replacement's first rest, after the replayed document, sets its
    // baseline again.
    client.wait_log(RESTED);
    change(&mut client, &uri, 3);
    replaced(&mut client, 3);
    client.wait_log(RESTED);
    change(&mut client, &uri, 4);
    let error = client.wait_log("it is not replaced again");
    assert_eq!(error.json["params"]["type"], 1, "it is an error");
    let answer = symbols(&mut client, &uri);
    assert!(code(&answer).is_none(), "{answer}");
    assert!(!saw_generation(&client, 4), "{:?}", client.seen);
}

#[test]
fn a_crashed_child_is_replaced_and_its_requests_get_content_modified() {
    let dir = workspace("crash");
    let mut client = started(&dir, options());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    let crash = client.call("nvs/test/crash", json!({}));
    assert_eq!(code(&crash.json), Some(CONTENT_MODIFIED), "{}", crash.json);
    let line = replaced(&mut client, 2);
    assert!(line.contains("ended unexpectedly"), "{line}");
    let answer = symbols(&mut client, &uri);
    assert!(answer["result"].is_array(), "{answer}");
}

#[test]
fn three_crashes_in_three_minutes_wait_for_the_next_edit() {
    let dir = workspace("crash-bound");
    let mut client = started(&dir, options());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    for generation in 2..=3 {
        client.call("nvs/test/crash", json!({}));
        replaced(&mut client, generation);
    }
    let crash = client.call("nvs/test/crash", json!({}));
    assert_eq!(code(&crash.json), Some(CONTENT_MODIFIED), "{}", crash.json);
    let shown = client.wait_for(|message| message["method"] == "window/showMessage");
    assert_eq!(shown.json["params"]["type"], 1, "{}", shown.json);
    // No child runs, so a request fails at once.
    let refused = symbols(&mut client, &uri);
    assert_eq!(code(&refused), Some(REQUEST_FAILED), "{refused}");
    // An edit inside the crash window starts none.
    change(&mut client, &uri, 2);
    let refused = symbols(&mut client, &uri);
    assert_eq!(code(&refused), Some(REQUEST_FAILED), "{refused}");
    assert!(!saw_generation(&client, 4), "{:?}", client.seen);
    // Once the window has passed, the next edit starts one child, which
    // answers.
    client.notify("nvs/test/windowPassed", json!({}));
    change(&mut client, &uri, 3);
    let line = replaced(&mut client, 4);
    assert!(line.contains("an edit came"), "{line}");
    let answer = symbols(&mut client, &uri);
    assert!(answer["result"].is_array(), "{answer}");
}

#[test]
fn every_replacement_is_logged_with_its_reason() {
    let dir = workspace("reasons");
    let mut client = started(&dir, options());
    let uri = lib(&dir);
    client.open(&uri, LIB);
    client.notify("nvs/test/replace", json!({}));
    let test = replaced(&mut client, 2);
    client.call("nvs/test/crash", json!({}));
    let crash = replaced(&mut client, 3);
    change(&mut client, &uri, 2);
    long_idle(&mut client);
    let idle = replaced(&mut client, 4);
    for (line, reason) in [
        (&test, "because a test asked for it"),
        (&crash, "because the analysis process ended unexpectedly"),
        (
            &idle,
            "because it was idle for 10 minutes after editor work",
        ),
    ] {
        assert!(line.contains(reason), "{line}");
        assert!(line.contains("live heap"), "{line}");
    }
    // The long idle's child reported its heap.
    assert!(idle.contains("Its live heap was"), "{idle}");
}

#[test]
fn the_replacement_checks_no_file_the_store_has() {
    let dir = workspace("warm");
    dir.write("user.nvs", USER);
    dir.write("other.nvs", USER.replace("total", "other").as_str());
    let data = dir.at(".nvsdata");
    // The first child builds the index cold. The open document's check and
    // the long idle save its record and the index, and then the front
    // replaces the child, which gets the document again in the replay.
    let mut client = Client::start(&[], &data, true);
    client.initialize(dir.root(), counting());
    client.wait_progress_end("nvs/indexing/1.1");
    let uri = lib(&dir);
    client.open(&uri, LIB);
    symbols(&mut client, &uri);
    long_idle(&mut client);
    replaced(&mut client, 2);
    client.wait_progress_end("nvs/indexing/2.1");
    let replacement = index_counts(&client.wait_log("index work: "));
    symbols(&mut client, &uri);
    let replacement_open = open_counts(&client);
    client.call("shutdown", Value::Null);
    client.notify("exit", Value::Null);
    client.wait_exit();
    client.wait_stderr_end();
    // A new `nvs lsp` on the same tree and data folder, sent the same start
    // and the same document, is a warm start.
    let mut warm = Client::start(&[], &data, false);
    warm.initialize(dir.root(), counting());
    warm.open(&uri, LIB);
    warm.wait_progress_end("nvs/indexing/1.1");
    let start = index_counts(&warm.wait_log("index work: "));
    symbols(&mut warm, &uri);
    let start_open = open_counts(&warm);
    assert_eq!(replacement, start, "the index's parsed and checked files");
    assert_eq!(replacement_open, start_open, "the open document's");
    // The document is parsed for its tree, and its check is the store's
    // record (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
    assert_eq!(
        replacement_open.1, 0,
        "the store has the open document's check"
    );
}

#[test]
fn the_front_grows_nothing_over_ten_replacements() {
    let dir = workspace("front-heap");
    dir.write("user.nvs", USER);
    let mut client = started(&dir, counting());
    let uri = lib(&dir);
    let user = nvs_lsp::uri_of(&dir.at("user.nvs"))
        .expect("a scratch path is UTF-8")
        .as_str()
        .to_owned();
    client.open(&uri, LIB);
    let mut heaps = Vec::new();
    for round in 1..=10_u64 {
        // An open, an edit and a close between two replacements. Every text
        // has the same length in every round.
        client.open(&user, USER);
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": round + 1 },
                "contentChanges": [{ "text": format!("{LIB}// {round:04}\n") }],
            }),
        );
        client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": user } }),
        );
        client.notify("nvs/test/replace", json!({}));
        replaced(&mut client, round + 1);
        heaps.push(front_live(&client.wait_log(nvs_lsp::front::AT_REST)));
    }
    assert_eq!(
        heaps[1], heaps[9],
        "the front's live heap after the second and the tenth replacement: {heaps:?}"
    );
}
