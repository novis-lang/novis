//! The progress a client is shown while the server indexes the workspace.
//!
//! A client that declared `window.workDoneProgress` gets one token created and
//! one run on it: `begin`, any number of `report`s, then `end`. A client that
//! did not declare it gets no progress message at all. An edit that queues
//! entries after that run ended begins a run of its own. The runs here wait on
//! the messages themselves and never on time.

use std::fs;
use std::time::Duration;

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use lsp_types::{InitializeParams, WorkspaceFolder};

/// One progress message the server sent, with its token.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Create(String),
    Begin(String),
    Report(String),
    End(String),
}

/// The progress message `message` is, if it is one.
fn seen(message: &Message) -> Option<Seen> {
    let token = |params: &serde_json::Value| params["token"].as_str().map(str::to_owned);
    match message {
        Message::Request(request) if request.method == "window/workDoneProgress/create" => {
            token(&request.params).map(Seen::Create)
        }
        Message::Notification(notification) if notification.method == "$/progress" => {
            let token = token(&notification.params)?;
            match notification.params["value"]["kind"].as_str()? {
                "begin" => Some(Seen::Begin(token)),
                "report" => Some(Seen::Report(token)),
                "end" => Some(Seen::End(token)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A workspace of three small files, with the check scope set to walk it.
fn workspace(name: &str, progress: bool) -> (nvs_repo::Scratch, InitializeParams) {
    let dir = nvs_repo::scratch(&format!("lsp-progress-{name}"));
    for (file, class) in [("a.nvs", "A"), ("b.nvs", "B"), ("c.nvs", "C")] {
        fs::write(dir.join(file), format!("<?nvs\nclass {class} {{}}\n")).expect("a fixture file");
    }
    // The client watches files itself, as VS Code does. A client that cannot
    // gets the server's own watcher, whose thread would race these exchanges.
    let mut capabilities = serde_json::json!({
        "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } },
    });
    if progress {
        capabilities["window"] = serde_json::json!({ "workDoneProgress": true });
    }
    let params = InitializeParams {
        workspace_folders: Some(vec![WorkspaceFolder {
            uri: nvs_lsp::uri_of(&dir).expect("a scratch path is UTF-8"),
            name: "workspace".to_owned(),
        }]),
        initialization_options: Some(serde_json::json!({ "check": { "scope": "workspace" } })),
        capabilities: serde_json::from_value(capabilities).expect("the protocol's own shape"),
        ..InitializeParams::default()
    };
    (dir, params)
}

/// Asserts `seen` is one created token and one run on it, in order:
/// `begin`, any number of `report`s, then `end`.
fn assert_one_run(seen: &[Seen]) {
    let Some(Seen::Create(token)) = seen.first() else {
        panic!("the first progress message creates the token: {seen:?}");
    };
    assert_eq!(
        seen.get(1),
        Some(&Seen::Begin(token.clone())),
        "the run begins right after the token is created: {seen:?}"
    );
    assert_eq!(
        seen.last(),
        Some(&Seen::End(token.clone())),
        "the run ends, and nothing follows its end: {seen:?}"
    );
    let middle = &seen[2..seen.len() - 1];
    assert!(
        middle.iter().all(|one| *one == Seen::Report(token.clone())),
        "only reports on the same token come between the begin and the end: {seen:?}"
    );
}

/// Queues `messages` between the handshake and `shutdown`/`exit`, runs the
/// server over all of them, and returns every message it sent.
fn serve_queued(params: InitializeParams, messages: Vec<Message>) -> Vec<Message> {
    let (server, client) = Connection::memory();
    let send = |message: Message| client.sender.send(message).expect("the channel is open");
    send(Message::Request(Request::new(
        RequestId::from(1),
        "initialize".to_owned(),
        params,
    )));
    send(Message::Notification(Notification::new(
        "initialized".to_owned(),
        serde_json::json!({}),
    )));
    for message in messages {
        send(message);
    }
    send(Message::Request(Request::new(
        RequestId::from(1000),
        "shutdown".to_owned(),
        serde_json::json!(null),
    )));
    send(Message::Notification(Notification::new(
        "exit".to_owned(),
        serde_json::json!(null),
    )));

    nvs_lsp::serve(&server).expect("the server served the exchange without a protocol error");
    drop(server);
    client.receiver.try_iter().collect()
}

/// `workspace/symbol`, which reads the declarations the index holds.
fn workspace_symbols() -> Message {
    Message::Request(Request::new(
        RequestId::from(2),
        "workspace/symbol".to_owned(),
        serde_json::json!({ "query": "" }),
    ))
}

/// A client that watches the files the server registers. The server asks it
/// to watch every `.nvs` file, and a surface edit written to disk to a file
/// nobody has open reaches the index: `workspace/symbol` finds the method it
/// added. The client answers each request the server sends, as VS Code does.
// covers: tools:editor/nvs-lsp
#[test]
fn a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher() {
    let (dir, mut params) = workspace("watched", true);
    params.capabilities = serde_json::from_value(serde_json::json!({
        "window": { "workDoneProgress": true },
        "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } },
    }))
    .expect("the protocol's own shape");
    let library = dir.join("a.nvs");
    let uri = nvs_lsp::uri_of(&library).expect("a scratch path is UTF-8");

    let (server, client) = Connection::memory();
    let serving = std::thread::spawn(move || nvs_lsp::serve(&server));
    let send = |message: Message| client.sender.send(message).expect("the server is reading");
    // A generous bound that only a hung server reaches: every wait below is
    // for a message the server sends without being asked again.
    let next = || {
        client
            .receiver
            .recv_timeout(Duration::from_secs(120))
            .expect("the server sends its next message")
    };
    let mut globs: Vec<String> = Vec::new();
    // Reads until `until` holds for a message, answers each request on the
    // way, and keeps every glob a registration names.
    let mut read_until = |until: &dyn Fn(&Message) -> bool| loop {
        let message = next();
        if let Message::Request(request) = &message {
            if request.method == "client/registerCapability" {
                for registration in request.params["registrations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    for watcher in registration["registerOptions"]["watchers"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        globs.extend(watcher["globPattern"].as_str().map(str::to_owned));
                    }
                }
            }
            send(Message::Response(Response::new_ok(
                request.id.clone(),
                serde_json::json!(null),
            )));
        }
        if until(&message) {
            return message;
        }
    };

    send(Message::Request(Request::new(
        RequestId::from(1),
        "initialize".to_owned(),
        params,
    )));
    read_until(&|message| matches!(message, Message::Response(_)));
    send(Message::Notification(Notification::new(
        "initialized".to_owned(),
        serde_json::json!({}),
    )));
    read_until(&|message| matches!(seen(message), Some(Seen::End(_))));

    fs::write(
        &library,
        "<?nvs\nclass A\n{\n    public function freshlyWritten(): int\n    {\n        return 1;\n    }\n}\n",
    )
    .expect("a fixture file");
    send(Message::Notification(Notification::new(
        "workspace/didChangeWatchedFiles".to_owned(),
        serde_json::json!({ "changes": [{ "uri": uri, "type": 2 }] }),
    )));
    send(Message::Request(Request::new(
        RequestId::from(2),
        "workspace/symbol".to_owned(),
        serde_json::json!({ "query": "freshlyWritten" }),
    )));
    let answer = read_until(
        &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(2)),
    );

    send(Message::Request(Request::new(
        RequestId::from(1000),
        "shutdown".to_owned(),
        serde_json::json!(null),
    )));
    read_until(
        &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(1000)),
    );
    send(Message::Notification(Notification::new(
        "exit".to_owned(),
        serde_json::json!(null),
    )));
    serving
        .join()
        .expect("the server thread did not panic")
        .expect("the server served without a protocol error");

    assert!(
        globs.iter().any(|glob| glob == "**/*.nvs"),
        "the server asks to watch every `.nvs` file: {globs:?}"
    );
    let Message::Response(response) = answer else {
        unreachable!("the answer is a response");
    };
    let found = serde_json::to_string(&response.response_result.ok()).expect("a JSON value");
    assert!(
        found.contains("freshlyWritten"),
        "`workspace/symbol` did not find the method written on disk: {found}"
    );
}

#[test]
fn a_client_that_shows_progress_sees_one_indexing_run_from_begin_to_end() {
    let (_dir, params) = workspace("idle", true);
    let (server, client) = Connection::memory();
    let serving = std::thread::spawn(move || nvs_lsp::serve(&server));
    let send = |message: Message| client.sender.send(message).expect("the server is reading");
    // A generous bound that only a hung server reaches: every wait below is
    // for a message the server sends without being asked again.
    let next = || {
        client
            .receiver
            .recv_timeout(Duration::from_secs(120))
            .expect("the server sends its next message")
    };

    send(Message::Request(Request::new(
        RequestId::from(1),
        "initialize".to_owned(),
        params,
    )));
    assert!(
        matches!(next(), Message::Response(_)),
        "the handshake answer"
    );
    send(Message::Notification(Notification::new(
        "initialized".to_owned(),
        serde_json::json!({}),
    )));

    // The idle turns settle the queue with no request asking for it, and the
    // run ends once they have.
    let mut progress = Vec::new();
    loop {
        let message = next();
        // A client answers the request that creates the token, as VS Code does.
        if let Message::Request(request) = &message {
            send(Message::Response(Response::new_ok(
                request.id.clone(),
                serde_json::json!(null),
            )));
        }
        if let Some(one) = seen(&message) {
            let ended = matches!(one, Seen::End(_));
            progress.push(one);
            if ended {
                break;
            }
        }
    }

    send(Message::Request(Request::new(
        RequestId::from(1000),
        "shutdown".to_owned(),
        serde_json::json!(null),
    )));
    loop {
        let message = next();
        if matches!(&message, Message::Response(response) if response.id == RequestId::from(1000)) {
            break;
        }
        progress.extend(seen(&message));
    }
    send(Message::Notification(Notification::new(
        "exit".to_owned(),
        serde_json::json!(null),
    )));
    serving
        .join()
        .expect("the server thread did not panic")
        .expect("the server served without a protocol error");

    assert_one_run(&progress);
}

#[test]
fn a_whole_tree_request_ends_the_indexing_run_it_settles() {
    let (_dir, params) = workspace("settled", true);
    let sent = serve_queued(params, vec![workspace_symbols()]);
    let progress: Vec<Seen> = sent.iter().filter_map(seen).collect();
    assert_one_run(&progress);

    // The run ends before the server answers `shutdown`, so a client that
    // leaves next has no run left open.
    let end = sent
        .iter()
        .position(|message| matches!(seen(message), Some(Seen::End(_))))
        .expect("the run ends");
    let shutdown = sent
        .iter()
        .position(|message| {
            matches!(message, Message::Response(response) if response.id == RequestId::from(1000))
        })
        .expect("`shutdown` is answered");
    assert!(end < shutdown, "the end comes before the `shutdown` answer");
}

/// `nvs/fileKinds`, which a client asks the moment the server starts.
/// The work line a run's `end` logs names the run's duration last, after every
/// count a tool reads, so `bun nv lsp-start` reads the counts as before.
#[test]
fn the_index_work_line_names_the_runs_duration_after_its_counts() {
    let (_dir, params) = workspace("took", true);
    let sent = serve_queued(params, vec![workspace_symbols()]);
    let line = sent
        .iter()
        .find_map(|message| match message {
            Message::Notification(n) if n.method == "window/logMessage" => n.params["message"]
                .as_str()
                .filter(|line| line.starts_with("index work:"))
                .map(str::to_owned),
            _ => None,
        })
        .expect("the run's end logs its work line");
    let (counts, took) = line
        .rsplit_once("; took ")
        .unwrap_or_else(|| panic!("the work line names the run's duration: {line}"));
    let millis = took
        .strip_suffix(" ms")
        .unwrap_or_else(|| panic!("the duration is in milliseconds: {line}"));
    assert!(
        millis.parse::<u64>().is_ok(),
        "the duration is a whole number of milliseconds: {line}"
    );
    for count in [" parsed=", " checked=", " planned=", "; server work: "] {
        assert!(
            counts.contains(count),
            "every count comes before the duration: {line}"
        );
    }
}

fn file_kinds() -> Message {
    Message::Request(Request::new(
        RequestId::from(3),
        "nvs/fileKinds".to_owned(),
        serde_json::json!(null),
    ))
}

#[test]
fn the_file_kinds_asked_at_start_are_answered_before_the_index_is_read() {
    let (_dir, params) = workspace("kinds", true);
    let sent = serve_queued(params, vec![file_kinds(), workspace_symbols()]);
    let at = |found: &dyn Fn(&Message) -> bool, what: &str| {
        sent.iter()
            .position(found)
            .unwrap_or_else(|| panic!("{what}: {sent:?}"))
    };
    let answered = at(
        &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(3)),
        "`nvs/fileKinds` is answered",
    );
    let Message::Response(response) = &sent[answered] else {
        unreachable!("the position of a response");
    };
    assert_eq!(
        response.response_result.as_ref().ok(),
        Some(&serde_json::json!([])),
        "the answer is what the index holds, and no file was read yet"
    );
    let ended = at(
        &|message| matches!(seen(message), Some(Seen::End(_))),
        "the run ends",
    );
    let changed = at(
        &|message| matches!(message, Message::Notification(n) if n.method == "nvs/fileKindsChanged"),
        "the client is told the kinds changed",
    );
    assert!(answered < ended, "the answer did not wait for the index");
    assert!(
        answered < changed,
        "the client is told to ask again after the index is read"
    );
}

#[test]
fn a_client_that_does_not_show_progress_is_sent_none() {
    let (_dir, params) = workspace("hidden", false);
    let sent = serve_queued(params, vec![workspace_symbols()]);
    let progress: Vec<Seen> = sent.iter().filter_map(seen).collect();
    assert_eq!(
        progress,
        Vec::new(),
        "no progress for a client that did not declare it"
    );
    assert!(
        !sent
            .iter()
            .any(|message| matches!(message, Message::Notification(n) if n.method == "$/progress")),
        "no `$/progress` at all: {sent:?}"
    );
}

/// An edit that queues an entry another file's program reads, once the
/// start's run has ended, begins a second run on a new token. Its `end` is
/// followed by the index's work line, as the first run's is.
#[test]
fn an_edit_that_queues_entries_after_the_start_begins_a_run_of_its_own() {
    let (dir, params) = workspace("edit", true);
    let library = dir.join("a.nvs");
    let text =
        "<?nvs\nclass A\n{\n    public function f(): int\n    {\n        return 1;\n    }\n}\n";
    fs::write(&library, text).expect("a fixture file");
    fs::write(
        dir.join("b.nvs"),
        "<?nvs\nrequire './a.nvs';\n\nA $a = new A();\necho $a->f(), \"\\n\";\n",
    )
    .expect("a fixture file");
    let uri = nvs_lsp::uri_of(&library).expect("a scratch path is UTF-8");

    let (server, client) = Connection::memory();
    let serving = std::thread::spawn(move || nvs_lsp::serve(&server));
    let send = |message: Message| client.sender.send(message).expect("the server is reading");
    // A generous bound that only a hung server reaches: every wait below is
    // for a message the server sends without being asked again.
    let next = || {
        client
            .receiver
            .recv_timeout(Duration::from_secs(120))
            .expect("the server sends its next message")
    };
    // Reads until the `index work:` line that follows a run's `end`, answers
    // each request on the way as a client does, and returns the progress seen.
    let run = || {
        let mut progress = Vec::new();
        loop {
            let message = next();
            if let Message::Request(request) = &message {
                send(Message::Response(Response::new_ok(
                    request.id.clone(),
                    serde_json::json!(null),
                )));
            }
            if let Message::Notification(n) = &message
                && n.method == "window/logMessage"
                && n.params["message"]
                    .as_str()
                    .is_some_and(|line| line.starts_with("index work:"))
            {
                return progress;
            }
            progress.extend(seen(&message));
        }
    };

    send(Message::Request(Request::new(
        RequestId::from(1),
        "initialize".to_owned(),
        params,
    )));
    assert!(
        matches!(next(), Message::Response(_)),
        "the handshake answer"
    );
    send(Message::Notification(Notification::new(
        "initialized".to_owned(),
        serde_json::json!({}),
    )));
    let first = run();
    assert_one_run(&first);

    send(Message::Notification(Notification::new(
        "textDocument/didOpen".to_owned(),
        serde_json::json!({ "textDocument": {
            "uri": uri, "languageId": "nvs", "version": 1, "text": text,
        } }),
    )));
    send(Message::Notification(Notification::new(
        "textDocument/didChange".to_owned(),
        serde_json::json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": text.replace("f(): int", "f(int $n = 0): int") }],
        }),
    )));
    let second = run();
    assert_one_run(&second);
    assert_ne!(
        first.first(),
        second.first(),
        "the second run has a token of its own"
    );

    send(Message::Request(Request::new(
        RequestId::from(1000),
        "shutdown".to_owned(),
        serde_json::json!(null),
    )));
    while !matches!(next(), Message::Response(response) if response.id == RequestId::from(1000)) {}
    send(Message::Notification(Notification::new(
        "exit".to_owned(),
        serde_json::json!(null),
    )));
    serving
        .join()
        .expect("the server thread did not panic")
        .expect("the server served without a protocol error");
}

/// A client that cannot watch files, on a root the server cannot watch
/// either. The server logs the failed watch once, with its folder. A surface
/// edit written to disk then reaches the index at the long idle, where the
/// server compares what the index read with the disk: `workspace/symbol`
/// finds the method the edit added. The test hook fails the watch, and
/// `nvs/idle` moves the idle clock, so nothing here waits on time.
// covers: tools:editor/nvs-lsp
#[test]
fn a_watch_that_cannot_be_set_is_logged_once_and_stamps_are_checked() {
    let (dir, mut params) = workspace("watch-failed", true);
    params.capabilities = serde_json::from_value(serde_json::json!({
        "window": { "workDoneProgress": true },
    }))
    .expect("the protocol's own shape");
    params.initialization_options = Some(serde_json::json!({
        "check": { "scope": "workspace" },
        "count": { "work": true },
        "test": { "watchFails": true },
    }));
    let library = dir.join("a.nvs");

    let (server, client) = Connection::memory();
    let serving = std::thread::spawn(move || nvs_lsp::serve(&server));
    let send = |message: Message| client.sender.send(message).expect("the server is reading");
    let mut logged: Vec<String> = Vec::new();
    // Reads until `until` holds for a message, answers each request on the
    // way, and keeps every logged line. A generous bound that only a hung
    // server reaches: every wait is for a message the server sends.
    let mut read_until = |until: &dyn Fn(&Message) -> bool| loop {
        let message = client
            .receiver
            .recv_timeout(Duration::from_secs(120))
            .expect("the server sends its next message");
        match &message {
            Message::Request(request) => send(Message::Response(Response::new_ok(
                request.id.clone(),
                serde_json::json!(null),
            ))),
            Message::Notification(notification) if notification.method == "window/logMessage" => {
                logged.extend(notification.params["message"].as_str().map(str::to_owned));
            }
            _ => {}
        }
        if until(&message) {
            return message;
        }
    };
    let logs = |message: &Message, start: &str| {
        matches!(message, Message::Notification(notification)
            if notification.method == "window/logMessage"
                && notification.params["message"].as_str().is_some_and(|line| line.starts_with(start)))
    };

    send(Message::Request(Request::new(
        RequestId::from(1),
        "initialize".to_owned(),
        params,
    )));
    read_until(&|message| matches!(message, Message::Response(_)));
    send(Message::Notification(Notification::new(
        "initialized".to_owned(),
        serde_json::json!({}),
    )));
    read_until(&|message| matches!(seen(message), Some(Seen::End(_))));

    fs::write(
        &library,
        "<?nvs\nclass A\n{\n    public function freshlyWritten(): int\n    {\n        return 1;\n    }\n}\n",
    )
    .expect("a fixture file");
    send(Message::Notification(Notification::new(
        nvs_lsp::IDLE.to_owned(),
        serde_json::json!({ "seconds": 3600 }),
    )));
    read_until(&|message| logs(message, nvs_lsp::counting::LONG_IDLE));
    send(Message::Request(Request::new(
        RequestId::from(2),
        "workspace/symbol".to_owned(),
        serde_json::json!({ "query": "freshlyWritten" }),
    )));
    let answer = read_until(
        &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(2)),
    );

    send(Message::Request(Request::new(
        RequestId::from(1000),
        "shutdown".to_owned(),
        serde_json::json!(null),
    )));
    read_until(
        &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(1000)),
    );
    send(Message::Notification(Notification::new(
        "exit".to_owned(),
        serde_json::json!(null),
    )));
    serving
        .join()
        .expect("the server thread did not panic")
        .expect("the server served without a protocol error");

    let failed: Vec<&String> = logged
        .iter()
        .filter(|line| line.starts_with(nvs_lsp::WATCH_FAILED))
        .collect();
    assert_eq!(
        failed.len(),
        1,
        "the failed watch is logged once: {failed:?}"
    );
    let root = dir
        .path()
        .file_name()
        .expect("a scratch folder has a name")
        .to_string_lossy()
        .into_owned();
    assert!(
        failed[0].contains(&root),
        "the line names the folder {root}: {}",
        failed[0]
    );
    let Message::Response(response) = answer else {
        unreachable!("the answer is a response");
    };
    let found = serde_json::to_string(&response.response_result.ok()).expect("a JSON value");
    assert!(
        found.contains("freshlyWritten"),
        "`workspace/symbol` did not find the method written on disk: {found}"
    );
}

/// A file deleted from the disk leaves no mark in the change graph. No
/// request loads a deleted file again, so a mark left on it would stay until
/// the server ends. A changed file is marked, and its delete takes the mark
/// back; a file deleted with no change before it is never marked.
// covers: tools:editor/nvs-lsp
#[test]
fn a_deleted_file_leaves_no_mark() {
    let (dir, _) = workspace("deleted", false);
    let documents = nvs_lsp::Documents::new();
    let mut index =
        nvs_lsp::SymbolIndex::build(&documents, nvs_lsp::CheckScope::Workspace, Some(dir.path()));
    assert!(documents.marked().is_empty(), "a built index marks nothing");

    let changed = dir.join("b.nvs");
    fs::write(
        &changed,
        "<?nvs\nclass B\n{\n    public function added(): int\n    {\n        return 1;\n    }\n}\n",
    )
    .expect("a fixture file");
    index.refresh(&documents, &changed);
    let key = changed.canonicalize().expect("the file is on disk");
    assert_eq!(
        documents.marked(),
        [key],
        "a change to a file nobody has open marks it"
    );

    fs::remove_file(&changed).expect("the file is deleted");
    index.refresh(&documents, &changed);
    assert!(
        documents.marked().is_empty(),
        "the delete takes the mark back: {:?}",
        documents.marked()
    );

    let gone = dir.join("c.nvs");
    fs::remove_file(&gone).expect("the file is deleted");
    index.refresh(&documents, &gone);
    assert!(
        documents.marked().is_empty(),
        "a file deleted with no change before it is not marked: {:?}",
        documents.marked()
    );
}

/// An index file whose list count fits the bytes that remain only as single
/// bytes reserves no room for that many entries. Each entry takes many bytes,
/// so the load discards the file before it allocates for the list. Before the
/// count was checked against the size of one item, this load reserved the
/// count times the size of an entry in memory.
// covers: tools:editor/nvs-lsp
#[test]
fn an_index_file_with_a_hostile_count_reserves_no_more_than_it_holds() {
    let dir = nvs_repo::scratch("lsp-progress-hostile-count");
    fs::write(dir.join("a.nvs"), "<?nvs\nclass A {}\n").expect("a fixture file");
    let documents = nvs_lsp::Documents::new();
    let scope = nvs_lsp::CheckScope::Workspace;
    let index_dir = nvs_repo::scratch("lsp-progress-hostile-count-index");
    let file = index_dir.join("root.idx");
    nvs_lsp::SymbolIndex::build(&documents, scope, Some(dir.path()))
        .save_to(&file, dir.path())
        .expect("the index file is written");

    // The header a real file starts with: the magic, the format, the build
    // stamp and the root, a length and its bytes.
    let real = fs::read(&file).expect("the index file is read");
    let root_at = 6 + 4 + 32;
    let root_len = u32::from_le_bytes(real[root_at..root_at + 4].try_into().expect("four bytes"));
    let header = root_at + 4 + usize::try_from(root_len).expect("a length fits");
    // No paths, then a file count that equals the bytes left after it, and
    // that many zero bytes.
    let hostile: u32 = 256 * 1024;
    let mut body = real[..header].to_vec();
    body.extend_from_slice(&0_u32.to_le_bytes());
    body.extend_from_slice(&hostile.to_le_bytes());
    body.resize(body.len() + hostile as usize, 0);
    let checksum = blake3::hash(&body);
    body.extend_from_slice(checksum.as_bytes());
    fs::write(&file, &body).expect("the hostile index file is written");

    let before = nvs_runtime::budget::allocated_bytes();
    let loaded = nvs_lsp::SymbolIndex::load_from(&documents, scope, Some(dir.path()), &file);
    let allocated = nvs_runtime::budget::allocated_bytes() - before;
    drop(loaded);
    // The load reads the file once and plans the tree of one file. An entry
    // is hundreds of bytes, so a reservation for the count is many times this.
    let bound = 8 * body.len();
    assert!(
        allocated < bound,
        "the load allocated {allocated} bytes for a {}-byte file, over {bound}",
        body.len()
    );
}

/// Whether `message` is the `index work:` line that ends an index run.
fn index_work(message: &Message) -> bool {
    matches!(message, Message::Notification(n)
        if n.method == "window/logMessage"
            && n.params["message"].as_str().is_some_and(|line| line.starts_with("index work:")))
}

/// A server on its own thread, and the client's end of the connection. Each
/// read answers the requests the server sends on the way, as VS Code does.
struct Session {
    client: Connection,
    serving: std::thread::JoinHandle<Result<(), nvs_lsp::ServerError>>,
}

impl Session {
    /// Starts the server with `params`, and returns once its first index run
    /// logged its work line.
    fn start(params: InitializeParams) -> Self {
        let (server, client) = Connection::memory();
        let serving = std::thread::spawn(move || nvs_lsp::serve(&server));
        let session = Self { client, serving };
        session.send(Message::Request(Request::new(
            RequestId::from(1),
            "initialize".to_owned(),
            params,
        )));
        session.read_until(&|message| matches!(message, Message::Response(_)));
        session.send(Message::Notification(Notification::new(
            "initialized".to_owned(),
            serde_json::json!({}),
        )));
        session.read_until(&index_work);
        session
    }

    fn send(&self, message: Message) {
        self.client
            .sender
            .send(message)
            .expect("the server is reading");
    }

    /// Reads until `until` holds for a message, and returns that message. A
    /// generous bound that only a hung server reaches: every wait is for a
    /// message the server sends without being asked again.
    fn read_until(&self, until: &dyn Fn(&Message) -> bool) -> Message {
        loop {
            let message = self
                .client
                .receiver
                .recv_timeout(Duration::from_secs(120))
                .expect("the server sends its next message");
            if let Message::Request(request) = &message {
                self.send(Message::Response(Response::new_ok(
                    request.id.clone(),
                    serde_json::json!(null),
                )));
            }
            if until(&message) {
                return message;
            }
        }
    }

    /// Sends `method` as request `id` and returns its result as JSON text.
    fn ask(&self, id: i32, method: &str, params: serde_json::Value) -> String {
        self.send(Message::Request(Request::new(
            RequestId::from(id),
            method.to_owned(),
            params,
        )));
        let answer = self.read_until(
            &|message| matches!(message, Message::Response(response) if response.id == RequestId::from(id)),
        );
        let Message::Response(response) = answer else {
            unreachable!("the answer is a response");
        };
        serde_json::to_string(&response.response_result.ok()).expect("a JSON value")
    }

    /// The `workspace/didChangeWatchedFiles` a watcher sends for `changes`,
    /// each a path and its kind: 1 created, 2 changed, 3 deleted.
    fn watched(&self, changes: &[(&std::path::Path, u8)]) {
        let changes: Vec<serde_json::Value> = changes
            .iter()
            .map(|(path, kind)| {
                serde_json::json!({
                    "uri": nvs_lsp::uri_of(path).expect("a scratch path is UTF-8"),
                    "type": kind,
                })
            })
            .collect();
        self.send(Message::Notification(Notification::new(
            "workspace/didChangeWatchedFiles".to_owned(),
            serde_json::json!({ "changes": changes }),
        )));
    }

    /// Shuts the server down and checks that it served without an error.
    fn finish(self) {
        self.ask(1000, "shutdown", serde_json::json!(null));
        self.send(Message::Notification(Notification::new(
            "exit".to_owned(),
            serde_json::json!(null),
        )));
        self.serving
            .join()
            .expect("the server thread did not panic")
            .expect("the server served without a protocol error");
    }
}

/// A folder renamed on disk reaches the index. A watcher reports the rename as
/// the old folder deleted and the new one created, with no event for the file
/// inside. `workspace/symbol` then finds the method under the new folder, and
/// nothing under the old one.
// covers: tools:editor/nvs-lsp
#[test]
fn a_renamed_folder_reaches_the_index() {
    let (dir, params) = workspace("renamed-folder", true);
    let old = dir.join("invoices");
    fs::create_dir(&old).expect("the scratch directory is writable");
    fs::write(
        old.join("Invoice.nvs"),
        "<?nvs\nclass Invoice\n{\n    public function settleOverdue(): int\n    {\n        return 1;\n    }\n}\n",
    )
    .expect("a fixture file");
    let session = Session::start(params);
    let before = session.ask(
        2,
        "workspace/symbol",
        serde_json::json!({ "query": "settleOverdue" }),
    );
    assert!(
        before.contains("invoices"),
        "the index holds the method in its first folder: {before}"
    );

    let new = dir.join("billing");
    fs::rename(&old, &new).expect("the folder is renamed");
    session.watched(&[(&old, 3), (&new, 1)]);
    session.read_until(&index_work);
    let after = session.ask(
        3,
        "workspace/symbol",
        serde_json::json!({ "query": "settleOverdue" }),
    );
    session.finish();
    assert!(
        after.contains("billing"),
        "the method is found under the new folder: {after}"
    );
    assert!(
        !after.contains("invoices"),
        "nothing is left under the old folder: {after}"
    );
}

/// The ledger fixture's `.nvsx` over a component that imports `import`, so two
/// names give two files with different bytes and the same manifest.
fn ledger_nvsx(import: &str) -> Vec<u8> {
    let fixture = nvs_repo::path("tests/conformance/ext/fixtures/ledger");
    let manifest = fs::read(fixture.join("manifest.json")).expect("the fixture's manifest");
    let receipt = fs::read_to_string(fixture.join("source/Ledger/Receipt.nvs.src"))
        .expect("the fixture's source file");
    let source = format!(
        "{{\"source\": 1, \"files\": [{{\"path\": \"Ledger/Receipt.nvs\", \"text\": {receipt:?}}}]}}"
    );
    let component = wat::parse_str(format!("(component (import \"{import}\" (func)))"))
        .expect("the component parses");
    let nvsx = nvs_ext::pack::append_section(component, nvs_ext::section::MANIFEST, &manifest);
    nvs_ext::pack::append_section(nvsx, nvs_ext::section::SOURCE, source.as_bytes())
}

/// An `.nvsx` written on disk reaches the index. The `nvs.toml` pins a file
/// whose bytes are not on disk yet, so at the start the extension class is
/// unknown and a closed file's call to it is no use of it. Once the pinned
/// file is written and the watcher reports it, the index analyses that file
/// again: `textDocument/references` from an open file finds the closed
/// file's call.
// covers: tools:editor/nvs-lsp
#[test]
fn an_nvsx_edit_on_disk_reaches_the_index() {
    let (dir, params) = workspace("nvsx-edit", true);
    let pinned = ledger_nvsx("missing");
    let nvsx = dir.join("shop.nvsx");
    fs::write(&nvsx, ledger_nvsx("other")).expect("the scratch directory is writable");
    fs::write(
        dir.join("nvs.toml"),
        format!(
            "[[extension]]\npath = 'shop.nvsx'\nsha256 = \"{}\"\n",
            nvs_ext::load::pin(&pinned)
        ),
    )
    .expect("the scratch directory is writable");
    fs::write(dir.join("use.nvs"), "<?nvs\nShop\\Ledger::echoInt(7);\n").expect("a fixture file");
    let session = Session::start(params);

    let opened = dir.join("open.nvs");
    let text = "<?nvs\nShop\\Ledger::echoInt(1);\n";
    fs::write(&opened, text).expect("a fixture file");
    let uri = nvs_lsp::uri_of(&opened).expect("a scratch path is UTF-8");
    session.send(Message::Notification(Notification::new(
        "textDocument/didOpen".to_owned(),
        serde_json::json!({ "textDocument": {
            "uri": uri, "languageId": "nvs", "version": 1, "text": text,
        } }),
    )));
    let references = serde_json::json!({
        "textDocument": { "uri": uri },
        "position": { "line": 1, "character": 15 },
        "context": { "includeDeclaration": false },
    });
    let before = session.ask(2, "textDocument/references", references.clone());
    assert!(
        !before.contains("use.nvs"),
        "with the pin unmet, the closed file's call is no use: {before}"
    );

    fs::write(&nvsx, &pinned).expect("the scratch directory is writable");
    session.watched(&[(&nvsx, 2)]);
    let after = session.ask(3, "textDocument/references", references);
    session.finish();
    assert!(
        after.contains("use.nvs"),
        "the closed file's call is found once the `.nvsx` is on disk: {after}"
    );
}
