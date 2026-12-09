//! `nvs lsp` is a front that runs the analysis in a child process and can
//! replace it without the editor seeing a second server
//! (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
//!
//! Every test starts the built binary and drives it as an editor does, through
//! `lsp_client`. A replacement is asked for with the front's debug-build hook,
//! the `nvs/test/replace` notification. Nothing waits on time: each step waits
//! for the message that shows the step happened.

mod lsp_client;

use std::collections::HashSet;

use lsp_client::Client;
use nvs_test::temp::TempDir;
use serde_json::{Value, json};

/// A class on disk.
const LIB: &str = "<?nvs\nclass Counter {\n    public int $count = 0;\n    \
                   public function bump(): int {\n        return $this->count;\n    }\n}\n";

/// A program on disk that uses the class.
const MAIN: &str = "<?nvs\nrequire 'lib.nvs';\nvar $c = new Counter();\n\
                    echo $c->bump();\necho $c->count;\n";

/// The settings every test starts with: the whole workspace, and no wait
/// before an edit is checked.
fn options() -> Value {
    json!({ "check": { "scope": "workspace" }, "lsp": { "debounce": 0 } })
}

/// A workspace of [`LIB`] and [`MAIN`], with its data folder inside it. The
/// project walk skips a dot-folder, so the data folder is never analysed.
fn workspace(name: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-front-{name}")));
    dir.write("lib.nvs", LIB);
    dir.write("main.nvs", MAIN);
    dir
}

/// The URI of `name` in `dir`.
fn uri(dir: &TempDir, name: &str) -> String {
    nvs_lsp::uri_of(&dir.at(name))
        .expect("a scratch path is UTF-8")
        .as_str()
        .to_owned()
}

/// Starts `nvs lsp <args>` on `dir`, initializes it, and waits until the
/// first child's index is built.
fn started(dir: &TempDir, args: &[&str], watch_stderr: bool) -> Client {
    let mut client = Client::start(args, &dir.at(".nvsdata"), watch_stderr);
    client.initialize(dir.root(), options());
    client.wait_progress_end("nvs/indexing/1.1");
    client
}

/// Asks the front to replace its child, and waits until the new child's index
/// is built.
fn replace(client: &mut Client, generation: u64) {
    client.notify("nvs/test/replace", json!({}));
    client.wait_log(&format!("It is generation {generation}."));
    client.wait_progress_end(&format!("nvs/indexing/{generation}.1"));
}

/// The document symbols of `uri`, as JSON.
fn symbols(client: &mut Client, uri: &str) -> Value {
    client
        .call(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": uri } }),
        )
        .json["result"]
        .clone()
}

/// The names in a document symbol answer, depth first.
fn names(symbols: &Value) -> Vec<String> {
    let mut names = Vec::new();
    for symbol in symbols.as_array().into_iter().flatten() {
        names.extend(symbol["name"].as_str().map(str::to_owned));
        names.extend(self::names(&symbol["children"]));
    }
    names
}

#[test]
fn the_front_forwards_every_message_unchanged() {
    // The same session, once through the front and once with the analysis
    // alone. Each answer is the same bytes.
    let run = |args: &[&str], name: &str| {
        let dir = workspace(name);
        let mut client = Client::start(args, &dir.at(".nvsdata"), false);
        let initialized = client.initialize(dir.root(), options());
        client.wait_progress_end("nvs/indexing/1.1");
        let main = uri(&dir, "main.nvs");
        client.open(&main, MAIN);
        let published = client.wait_for(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == main.as_str()
        });
        let answered = client.call(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": main } }),
        );
        let hover = client.call(
            "textDocument/hover",
            json!({ "textDocument": { "uri": main }, "position": { "line": 3, "character": 10 } }),
        );
        [initialized, published, answered, hover].map(|message| {
            let text = String::from_utf8(message.bytes).expect("a message is UTF-8");
            text.replace(&uri(&dir, ""), "<root>/")
        })
    };
    let front = run(&[], "forward-front");
    let alone = run(&["--analysis"], "forward-alone");
    assert_eq!(
        front, alone,
        "the front changes no byte of what the analysis sends"
    );
}

#[test]
fn a_replacement_gets_the_saved_initialize_settings_and_every_open_document() {
    let dir = workspace("replay");
    let mut client = started(&dir, &[], false);
    let lib = uri(&dir, "lib.nvs");
    // The open text of `lib.nvs` has a method the file on disk does not.
    let unsaved = LIB.replace(
        "    public function bump",
        "    public function onlyInTheEditor(): int { return 1; }\n    public function bump",
    );
    client.open(&lib, &unsaved);
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": { "check": { "scope": "workspace" }, "lsp": { "debounce": 0 },
                              "codeLens": { "enable": false } } }),
    );
    let lens = |client: &mut Client| {
        client
            .call(
                "textDocument/codeLens",
                json!({ "textDocument": { "uri": lib } }),
            )
            .json["result"]
            .clone()
    };
    assert_eq!(
        lens(&mut client),
        Value::Null,
        "the setting turned the lenses off"
    );

    replace(&mut client, 2);

    assert!(
        names(&symbols(&mut client, &lib)).contains(&"onlyInTheEditor".to_owned()),
        "the new child has the open document's text, not the file's"
    );
    assert_eq!(
        lens(&mut client),
        Value::Null,
        "the new child has the changed setting"
    );
    let initialize_answers = client
        .seen
        .iter()
        .filter(|message| message.json.get("method").is_none() && message.json["id"] == 1)
        .count();
    assert_eq!(
        initialize_answers, 1,
        "the editor gets one `initialize` answer"
    );
    // A child sends a lens refresh of its own when a setting changes, so only
    // the front's are counted.
    for method in [
        "workspace/semanticTokens/refresh",
        "workspace/inlayHint/refresh",
        "workspace/codeLens/refresh",
    ] {
        let from_front = client
            .seen_method(method)
            .into_iter()
            .filter(|request| {
                request["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("nvs/front/"))
            })
            .count();
        assert_eq!(from_front, 1, "the front sends {method} once");
    }
}

#[test]
fn an_incremental_change_keeps_the_mirror_equal_to_the_child_s_text() {
    let dir = workspace("incremental");
    let mut client = started(&dir, &[], false);
    let lib = uri(&dir, "lib.nvs");
    // A line with characters outside the Basic Multilingual Plane, so a
    // position in UTF-16 is not a byte offset.
    let text = LIB.replace("<?nvs\n", "<?nvs\n// 😀 é 😀\n");
    client.open(&lib, &text);
    let edits = [
        // Renames `bump` to `bumpTwice`, on the line after the comment.
        (((4, 20), (4, 24)), "bumpTwice"),
        // Replaces the second emoji with text, in UTF-16 units.
        (((1, 8), (1, 10)), "x"),
        // Adds a method after the class body's first line.
        (
            ((2, 15), (2, 15)),
            "\n    public function added(): int { return 2; }",
        ),
    ];
    for (version, (((start_line, start), (end_line, end)), new)) in (2..).zip(edits) {
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": lib, "version": version },
                "contentChanges": [{
                    "range": { "start": { "line": start_line, "character": start },
                               "end": { "line": end_line, "character": end } },
                    "text": new,
                }],
            }),
        );
    }
    let before = symbols(&mut client, &lib);
    assert!(
        names(&before).contains(&"bumpTwice".to_owned()),
        "the edits were applied"
    );
    assert!(
        names(&before).contains(&"added".to_owned()),
        "the edits were applied"
    );

    replace(&mut client, 2);

    assert_eq!(
        symbols(&mut client, &lib),
        before,
        "the new child's text is the old child's, to every position"
    );
}

#[test]
fn ids_and_tokens_differ_between_children() {
    let dir = workspace("ids");
    let mut client = started(&dir, &[], false);
    replace(&mut client, 2);
    let tokens = |generation: &str| -> HashSet<String> {
        client
            .seen_method("window/workDoneProgress/create")
            .into_iter()
            .filter_map(|request| request["params"]["token"].as_str())
            .filter(|token| token.starts_with(&format!("nvs/indexing/{generation}.")))
            .map(str::to_owned)
            .collect()
    };
    let (first, second) = (tokens("1"), tokens("2"));
    assert!(
        !first.is_empty() && !second.is_empty(),
        "each child made a token"
    );
    assert!(
        first.is_disjoint(&second),
        "no token repeats across children"
    );
    // The ids a child numbers, and the front's own. A refresh a child sends
    // keeps one id for every refresh, because its answer is dropped.
    let ids: Vec<&str> = client
        .seen
        .iter()
        .filter(|message| message.json.get("method").is_some())
        .filter_map(|message| message.json.get("id")?.as_str())
        .filter(|id| id.starts_with("nvs/indexing/") || id.starts_with("nvs/front/"))
        .collect();
    let unique: HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(
        unique.len(),
        ids.len(),
        "no numbered request id repeats: {ids:?}"
    );
}

#[test]
fn a_repeated_registration_is_answered_by_the_front() {
    let dir = workspace("register");
    let mut client = started(&dir, &[], false);
    replace(&mut client, 2);
    assert_eq!(
        client.seen_method("client/registerCapability").len(),
        1,
        "the editor sees the watcher registered once"
    );
}

#[test]
fn a_progress_begun_by_an_ended_child_is_ended() {
    // Many files, so the first child is still indexing when it is replaced.
    let dir = workspace("progress");
    for n in 0..400 {
        dir.write(
            &format!("many/f{n}.nvs"),
            &format!("<?nvs\nfunction f{n}(int $n): int\n{{\n    return $n + {n};\n}}\n"),
        );
    }
    let mut client = Client::start(&[], &dir.at(".nvsdata"), false);
    client.initialize(dir.root(), options());
    client.wait_for(|message| {
        message["method"] == "$/progress" && message["params"]["value"]["kind"] == "begin"
    });
    client.notify("nvs/test/replace", json!({}));
    client.wait_log("It is generation 2.");
    client.wait_progress_end("nvs/indexing/2.1");
    let kinds = |token: &str, kind: &str| {
        client
            .seen_method("$/progress")
            .into_iter()
            .filter(|progress| {
                progress["params"]["token"] == token && progress["params"]["value"]["kind"] == kind
            })
            .count()
    };
    assert_eq!(kinds("nvs/indexing/1.1", "begin"), 1);
    assert_eq!(
        kinds("nvs/indexing/1.1", "end"),
        1,
        "the first child's progress was ended once"
    );
}

#[test]
fn a_message_during_a_replacement_waits_and_keeps_its_order() {
    let dir = workspace("order");
    let mut client = started(&dir, &[], false);
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    client.notify("nvs/test/replace", json!({}));
    // Sent while the first child ends. Both wait, and reach the new child
    // after the replay, in this order.
    let renamed = LIB.replace("bump", "bumpLater");
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": lib, "version": 2 },
                "contentChanges": [{ "text": renamed }] }),
    );
    let names = names(&symbols(&mut client, &lib));
    assert!(
        names.contains(&"bumpLater".to_owned()),
        "the change reached the child first"
    );
    assert!(
        client.seen_method("window/logMessage").iter().any(|log| {
            log["params"]["message"]
                .as_str()
                .is_some_and(|line| line.contains("generation 2"))
        }),
        "the answer came from the new child"
    );
}

#[test]
fn the_child_exits_when_the_front_s_pipe_closes() {
    let dir = workspace("pipe");
    let mut client = started(&dir, &[], true);
    // The child holds the front's standard error, so the pipe ends only once
    // the child has ended too.
    client.kill();
    client.wait_stderr_end();
}

/// `RequestFailed`, the front's answer while no child runs.
const REQUEST_FAILED: i64 = -32803;

/// Starts `nvs lsp` on `dir` with the debug build's child hook `hook`
/// ([`nvs_lsp::front::TEST_CHILD`]), as [`started`] does.
fn started_with_hook(dir: &TempDir, hook: &str) -> Client {
    let mut client = Client::start_with(
        &[],
        &dir.at(".nvsdata"),
        false,
        &[(nvs_lsp::front::TEST_CHILD, hook)],
    );
    client.initialize(dir.root(), options());
    client.wait_progress_end("nvs/indexing/1.1");
    client
}

/// Sends a whole-text `didChange` of `uri` at `version`.
fn change(client: &mut Client, uri: &str, version: i64) {
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": LIB }] }),
    );
}

/// Asks for `uri`'s symbols, and returns the error of the answer.
fn refused(client: &mut Client, uri: &str) -> Value {
    client
        .call(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": uri } }),
        )
        .json["error"]
        .clone()
}

/// Whether any log line so far says the front started `generation`.
fn saw_generation(client: &Client, generation: u64) -> bool {
    let line = format!("It is generation {generation}.");
    client.seen_method("window/logMessage").iter().any(|log| {
        log["params"]["message"]
            .as_str()
            .is_some_and(|text| text.contains(&line))
    })
}

#[test]
fn a_length_past_the_cap_ends_the_front_cleanly() {
    let dir = workspace("cap");
    let mut client = started(&dir, &[], true);
    // One tebibyte. A front that reserved it would fail the allocation and
    // abort, with another message.
    client.send_raw(b"Content-Length: 1099511627776\r\n\r\n");
    assert!(
        !client.wait_exit().success(),
        "the front ends with a failure"
    );
    let written = client.wait_stderr_end();
    assert!(
        written.contains("is 1099511627776 bytes long. The limit is 268435456 bytes"),
        "{written}"
    );
}

#[test]
fn a_child_that_runs_on_after_its_input_closes_is_ended() {
    let dir = workspace("runs-on");
    let mut client = started_with_hook(&dir, "runs-on");
    // The first child keeps its output open after its input closes, so only
    // the front's deadline ends it.
    replace(&mut client, 2);
    assert!(
        client.seen_method("window/logMessage").iter().any(|log| {
            log["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("did not end 2 s after its input closed"))
        }),
        "{:?}",
        client.seen
    );
}

#[test]
fn a_failed_start_tells_the_editor_and_leaves_the_front_stopped() {
    let dir = workspace("cannot-start");
    let mut client = started_with_hook(&dir, "cannot-start");
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    client.notify("nvs/test/replace", json!({}));
    let shown = client.wait_for(|message| message["method"] == "window/showMessage");
    assert_eq!(shown.json["params"]["type"], 1, "{}", shown.json);
    assert!(
        shown.json["params"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("could not start")),
        "{}",
        shown.json
    );
    // The front is up and answers every request itself.
    let error = refused(&mut client, &lib);
    assert_eq!(error["code"], REQUEST_FAILED, "{error}");
    // An edit at once does not start one: the failed start fills the window.
    change(&mut client, &lib, 2);
    let error = refused(&mut client, &lib);
    assert_eq!(error["code"], REQUEST_FAILED, "{error}");
    let answer = client.call("shutdown", Value::Null);
    assert_eq!(answer.json["result"], Value::Null, "{}", answer.json);
    client.notify("exit", Value::Null);
    assert!(client.wait_exit().success(), "the front exits at `exit`");
}

#[test]
fn a_child_of_another_build_asks_for_a_restart() {
    let dir = workspace("other-build");
    let mut client = started_with_hook(&dir, "other-build");
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    client.notify("nvs/test/replace", json!({}));
    let shown = client.wait_for(|message| message["method"] == "window/showMessage");
    let text = shown.json["params"]["message"].as_str().unwrap_or_default();
    assert!(text.contains("was updated"), "{text}");
    assert!(text.contains("Restart the language server"), "{text}");
    let error = refused(&mut client, &lib);
    assert_eq!(error["code"], REQUEST_FAILED, "{error}");
    // No edit starts another child, even with the crash window empty.
    client.notify("nvs/test/windowPassed", json!({}));
    change(&mut client, &lib, 2);
    let error = refused(&mut client, &lib);
    assert_eq!(error["code"], REQUEST_FAILED, "{error}");
    assert!(!saw_generation(&client, 3), "{:?}", client.seen);
}

#[test]
fn a_child_that_crashes_at_every_start_is_started_once_per_window() {
    let dir = workspace("exits");
    let mut client = started_with_hook(&dir, "exits");
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    // Generations 2, 3 and 4 end at their start: three crashes stop the front.
    client.notify("nvs/test/replace", json!({}));
    client.wait_log("It is generation 4.");
    client.wait_for(|message| message["method"] == "window/showMessage");
    // An edit inside the window starts nothing, and changes the kept text.
    change(&mut client, &lib, 2);
    let error = refused(&mut client, &lib);
    assert_eq!(error["code"], REQUEST_FAILED, "{error}");
    assert!(!saw_generation(&client, 5), "{:?}", client.seen);
    // Once the window has passed, an edit starts the next one.
    client.notify("nvs/test/windowPassed", json!({}));
    change(&mut client, &lib, 3);
    client.wait_log("It is generation 5.");
}

#[test]
fn a_planned_replace_waits_for_open_requests() {
    let dir = workspace("asked");
    let mut client = started(&dir, &[], false);
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    // A changed lens setting makes the child ask the editor for a lens
    // refresh, which stays unanswered.
    client.hold = true;
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": { "check": { "scope": "workspace" }, "lsp": { "debounce": 0 },
                              "codeLens": { "enable": false } } }),
    );
    let asked = client.wait_for(|message| message["method"] == "workspace/codeLens/refresh");
    client.notify("nvs/test/replace", json!({}));
    // Both answers come from the first child. A replacement after the first
    // would log its line before the second answer.
    symbols(&mut client, &lib);
    symbols(&mut client, &lib);
    assert!(!saw_generation(&client, 2), "{:?}", client.seen);
    // The answer closes the last open request, and the replacement starts.
    client.hold = false;
    client.send(&json!({ "jsonrpc": "2.0", "id": asked.json["id"], "result": null }));
    client.wait_log("It is generation 2.");
}

#[test]
fn the_folders_the_front_keeps_are_the_current_set() {
    let dir = workspace("folders");
    let mut client = Client::start(&[], &dir.at(".nvsdata"), false);
    client.initialize(
        dir.root(),
        json!({ "check": { "scope": "workspace" }, "lsp": { "debounce": 0 },
                "count": { "work": true } }),
    );
    client.wait_progress_end("nvs/indexing/1.1");
    let lib = uri(&dir, "lib.nvs");
    client.open(&lib, LIB);
    let other = json!([{ "uri": uri(&dir, "other"), "name": "other" }]);
    let mut heaps = Vec::new();
    for round in 1..=4_u64 {
        // A folder added and removed again, many times. The front keeps the
        // current folders, so this adds nothing it keeps.
        for _ in 0..50 {
            client.notify(
                "workspace/didChangeWorkspaceFolders",
                json!({ "event": { "added": other, "removed": [] } }),
            );
            client.notify(
                "workspace/didChangeWorkspaceFolders",
                json!({ "event": { "added": [], "removed": other } }),
            );
        }
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": lib, "version": round + 1 },
                "contentChanges": [{ "text": format!("{LIB}// {round:04}\n") }],
            }),
        );
        client.notify("nvs/test/replace", json!({}));
        client.wait_log(&format!("It is generation {}.", round + 1));
        heaps.push(front_live(&client.wait_log(nvs_lsp::front::AT_REST)));
    }
    assert_eq!(
        heaps[1], heaps[3],
        "the front's live heap after the second and the fourth replacement: {heaps:?}"
    );
}

/// The bytes of the front's [`nvs_lsp::front::AT_REST`] line.
fn front_live(line: &lsp_client::Received) -> i64 {
    let text = line.json["params"]["message"]
        .as_str()
        .expect("a log line has a message");
    text.split(nvs_lsp::front::AT_REST)
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|bytes| bytes.parse().ok())
        .expect("the live heap is a whole number")
}

#[test]
fn shutdown_and_exit_end_both_processes() {
    let dir = workspace("exit");
    let mut client = started(&dir, &[], true);
    let answer = client.call("shutdown", Value::Null);
    assert_eq!(answer.json["result"], Value::Null);
    client.notify("exit", Value::Null);
    assert!(
        client.wait_exit().success(),
        "the front exits with success after `shutdown`"
    );
    client.wait_stderr_end();
}
