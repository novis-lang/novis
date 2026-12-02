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
