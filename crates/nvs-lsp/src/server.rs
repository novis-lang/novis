//! The connection, the handshake, and the loop that reads it.
//!
//! One reader thread, one writer thread and this one — the three
//! `rule:ide/the-server-is-synchronous` names — and, while index entries
//! wait, the workers that analyse them ([`crate::workers`]). A message is
//! taken off the channel, answered, and the next one is taken; there is no
//! executor to hand it to and nothing here returns a `Future`. While entries
//! wait, the loop waits on the client and on the workers' results together,
//! and a message goes first.
//!
//! **[`answer`] is the dispatch, and a refusal is one of its answers.** Every
//! request gets a response: an arm's when there is one, and `MethodNotFound`
//! otherwise, because a client waiting on a response that never comes is a
//! client that hangs. The set with an arm grows as
//! `rule:ide/the-request-set-is-closed`'s list is implemented; the set that
//! gets a refusal is everything outside that list, permanently.
//!
//! **A `$/cancelRequest` stops a request this thread has not reached yet.**
//! Before a request is answered, [`cancelled`] reads what the channel already
//! holds, and a cancel naming the request is answered with `RequestCancelled`
//! and no work. A cancel for a request already answered is dropped, because
//! there is nothing left to stop.
//!
//! **A running request or edit stops at its next stop point.** A request that
//! settles waiting entries first ([`Wants`]) asks [`stop_request`] between two
//! filed results and once more before it answers. References, implementation,
//! rename and the hierarchies settle only the entries whose files use the name
//! they are about, and a command settles the whole queue. A cancel naming it answers `RequestCancelled`,
//! and an edit of any document answers `ContentModified` ([`Stopped`]). An
//! edit's analysis asks [`outdated`] before it starts and before it publishes,
//! and a newer edit of the same document queued by then stops it. Each stop
//! point moves what the channel holds into the backlog, so the client's order
//! is kept. **Cost:** one non-blocking read of the channel per stop point.
//!
//! An arm answers out of the two stores it is handed — the open documents and
//! the one workspace symbol index — and out of what the client configured, and
//! writes nothing back to any of them. The
//! index is [`serve`]'s because the store it is built from is, and it is
//! refreshed in this loop rather than in an arm, which is what keeps every one
//! of its five features a reader
//! (`rule:ide/five-features-are-one-reference-index`).
//! A request carries no version — the client is asking about whatever it last
//! sent — so `rule:ide/the-server-is-synchronous`'s version check has nothing
//! to compare against here, and the one thing that would be wrong is analysing
//! a document the client has since replaced, which cannot happen on a thread
//! that reads the next message only after this one is answered.
//!
//! **The index build shows as progress in a client that can show it.** When
//! the client declared `window.workDoneProgress`, a start at the `Workspace`
//! scope sends one run of work-done progress: its `begin` before the survey,
//! its reports as the loop settles the waiting entries, and its `end` once none
//! waits. A scope change that rebuilds the index sends a fresh run.
//! [`Indexing`] is the whole of it, and [`serve`]'s loop calls it at every
//! turn.
//!
//! **`textDocument/publishDiagnostics` is the one diagnostic sent unasked**, and
//! [`publish`] is the whole of it: a document-sync notification is applied to
//! the store, and every open document it made stale is analysed and published
//! for. Which documents those are is [`Documents::to_republish`]'s answer
//! rather than this module's, and what goes into one is
//! [`crate::diagnostics::for_document`]'s and, at workspace scope,
//! [`crate::diagnostics::dimming`]'s.
//!
//! **An edit's share of that work waits out `nvs.lsp.debounce`**, and the next
//! keystroke in the same buffer replaces it, so a line being typed is analysed
//! once rather than once per character. [`reanalyse`] is the work and [`serve`]'s
//! loop is what holds it back; a request arriving in the window runs it first,
//! because an answer is about the buffer as it stands. A request with a later
//! edit to its document already queued behind it gets `ContentModified` and
//! runs nothing ([`superseded`]). Without that, every request between two
//! held-down keystrokes, such as an undo, runs the analysis the next keystroke
//! replaces, and the server falls behind the editor.
//!
//! **The completion files are loaded once, beside the index, and kept current
//! by the client's watcher** (`rule:ide/completion-files-offer-values-at-named-parameters`
//! § *How it stays current*). When the client can register a watcher at run
//! time, [`serve`] asks it to watch [`completion_files::WATCHED`], every
//! `package.toml`, every `.nvs` file and every `nvs.toml` right after the
//! handshake. Every event raises the store's revision
//! ([`Documents::raise`]), which is how a request learns that nothing changed
//! without a `stat` per file it depends on. A
//! `workspace/didChangeWatchedFiles` event is handed to
//! [`CompletionFiles::refresh`] path by path and is never a document-sync
//! notification. A `.nvs` file in it that no document has open is marked in
//! the index, as a close marks it, and an open one is left to its buffer. The registration's response carries nothing, so it is read
//! and ignored. A client that cannot register a watcher gets the server's own
//! ([`Watched`]), whose events arrive as the same notification.
//!
//! **What is wrong with a completion file is published on that file's own
//! URI**, with no version, because the file is not an open document. Every
//! completion file outside `vendor/` is published after the load and after
//! each watcher event, a file with nothing wrong as an empty list, and a file
//! that is gone gets one last empty list. Some findings compare a file with
//! the index ([`CompletionFiles::check`]), so they are published again when an
//! edit changes the index and changes what the check finds.
//!
//! **Two editor actions still load the program's files.** A completion after
//! a keystroke first runs the open document's analysis, and that analysis
//! loads the kept outputs of its program's files: about 200 files on the
//! `bun nv lsp-start --copies 16` tree, with a p95 of 0.6 to 0.7 s, though it
//! checks 2. A `didClose` reads the whole program there too, about 410 files
//! loaded. Both grow with the program the document belongs to.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::counting::Counting;
use crate::front::child::{self, UnderFront};
use crate::watcher::Watched;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{
    Cancel, DidChangeConfiguration, DidChangeTextDocument, DidChangeWatchedFiles,
    DidCloseTextDocument, DidOpenTextDocument, Notification as _, PublishDiagnostics,
};
use lsp_types::request::{
    ApplyWorkspaceEdit, CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls,
    CallHierarchyPrepare, CodeActionRequest, CodeLensRefresh, CodeLensRequest, Completion,
    DocumentHighlightRequest, DocumentLinkRequest, DocumentSymbolRequest, ExecuteCommand,
    FoldingRangeRequest, GotoDefinition, GotoImplementation, GotoTypeDefinition, HoverRequest,
    InlayHintRefreshRequest, InlayHintRequest, PrepareRenameRequest, References,
    RegisterCapability, Rename, Request as _, ResolveCompletionItem, SelectionRangeRequest,
    SemanticTokensFullDeltaRequest, SemanticTokensFullRequest, SemanticTokensRangeRequest,
    SignatureHelpRequest, TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes,
    WillRenameFiles, WorkspaceSymbolRequest,
};
use lsp_types::{
    AnnotatedTextEdit, ApplyWorkspaceEditParams, CallHierarchyIncomingCall,
    CallHierarchyIncomingCallsParams, CallHierarchyItem, CallHierarchyOutgoingCall,
    CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams, CodeAction, CodeActionKind,
    CodeActionOrCommand, CodeActionParams, CodeLens, CodeLensParams, Command, CompletionItem,
    CompletionParams, CompletionResponse, CompletionTriggerKind, CreateFile, CreateFileOptions,
    DidChangeConfigurationParams, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWatchedFilesRegistrationOptions, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentChangeOperation, DocumentChanges, DocumentHighlight,
    DocumentHighlightKind, DocumentHighlightParams, DocumentLink, DocumentLinkParams,
    DocumentSymbolParams, DocumentSymbolResponse, ExecuteCommandParams, FileSystemWatcher,
    FoldingRange, FoldingRangeParams, GlobPattern, GotoDefinitionParams, GotoDefinitionResponse,
    HoverParams, InitializeParams, InlayHint, InlayHintKind, InlayHintParams, Location, OneOf,
    OptionalVersionedTextDocumentIdentifier, Position, PrepareRenameResponse,
    PublishDiagnosticsParams, Range, ReferenceParams, Registration, RegistrationParams, RenameFile,
    RenameFilesParams, RenameParams, ResourceOp, SelectionRange, SelectionRangeParams,
    SemanticToken, SemanticTokens, SemanticTokensDelta, SemanticTokensDeltaParams,
    SemanticTokensEdit, SemanticTokensFullDeltaResult, SemanticTokensParams,
    SemanticTokensRangeParams, SemanticTokensRangeResult, SemanticTokensResult, SignatureHelp,
    SignatureHelpParams, SymbolKind, TextDocumentEdit, TextDocumentIdentifier,
    TextDocumentPositionParams, TextEdit, TypeHierarchyItem, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, Uri, WorkspaceEdit,
    WorkspaceSymbol, WorkspaceSymbolParams, WorkspaceSymbolResponse,
};
use nvs_diagnostics::{BytePos, PositionEncoding, SourceId, SourceMap, canonical_key};

use crate::actions;
use crate::calls;
use crate::capabilities::initialize_result;
use crate::card;
use crate::completion;
use crate::completion_files::{self, CompletionFiles, Finding, Reload};
use crate::definition;
use crate::diagnostics::{Phases, SOURCE, dimming, for_document};
use crate::directives;
use crate::document::{Analysed, Documents, analyse, directory_uri_of, path_of, uri_of};
use crate::file_kinds;
use crate::folding;
use crate::hints;
use crate::hover;
use crate::imports;
use crate::index::{CheckScope, DeclKind, Declaration, Site, SymbolIndex, symbol_at, tree};
use crate::lens_rows::LensRows;
use crate::links;
use crate::position::{encoding_of, offset_at, range_of};
use crate::progress::Indexing;
use crate::query;
use crate::reach::{Reach, reach};
use crate::recorded;
use crate::redactions;
use crate::regions;
use crate::rename::{self, Rewrite};
use crate::reports::Reports;
use crate::selection;
use crate::semantic;
use crate::settings::{Client, Settings};
use crate::stubs::Stubs;
use crate::symbols;

/// What a failure on the wire is reported as.
///
/// A protocol error, a malformed `initialize`, and a writer thread that died
/// are three different types and one outcome — this server cannot continue —
/// so the caller gets the message rather than a taxonomy it would only print.
pub type ServerError = Box<dyn Error + Sync + Send>;

/// Serve LSP on this process's standard input and output until the client
/// says `exit`.
///
/// The two io threads own the descriptors from here on, which is the whole of
/// `rule:ide/stdout-belongs-to-the-protocol`'s mechanism: nothing else in the
/// process may write a byte to stdout while this is running, and a `println!`
/// anywhere in the graph desynchronises the framing rather than printing
/// something a user sees.
///
/// The connection is dropped before the threads are joined, and that order is
/// the whole of why this process ever exits. The reader thread stops at the
/// `exit` notification, but the writer thread runs until the last sender on
/// its channel is gone — and the connection holds one. Joining while it is
/// still alive blocks forever, which an editor sees as an `nvs lsp` that
/// survives every session it started and has to be killed.
///
/// # Errors
///
/// Returns the first protocol or io failure. Both are terminal: a framing
/// error means the stream's position is no longer known.
pub fn run() -> Result<(), ServerError> {
    run_with(None, None)
}

/// [`run`], keeping each file's record in `store` between analyses
/// (`crate::records`). `nvs lsp --analysis` gives it the data folder's store.
///
/// `generation` is `Some` when a front started this process as its analysis
/// child (`crate::front`), and names which child it is. The generation goes
/// into every id and token this process makes, so no two children of one front
/// send the same one. A child also tells the front about its rests and its long
/// idle ([`crate::front::child`]). `None` is a whole server on its own, as the
/// first child.
///
/// # Errors
///
/// As [`run`].
pub fn run_with(
    store: Option<std::sync::Arc<dyn crate::Store>>,
    generation: Option<u64>,
) -> Result<(), ServerError> {
    let hook = generation.and_then(crate::front::child::Hook::of);
    if hook == Some(crate::front::child::Hook::Exits) {
        std::process::exit(crate::front::child::CRASH_EXIT);
    }
    let (connection, io_threads) = Connection::stdio();
    if let Some(generation) = generation {
        crate::front::child::announce(&connection, generation)?;
    }
    serve_generation(&connection, store, generation)?;
    drop(connection);
    io_threads.join()?;
    if hook == Some(crate::front::child::Hook::RunsOn) {
        // The input is closed and the output stays open, as a child that
        // does not end would leave them. The front ends it before this does.
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    Ok(())
}

/// Serve LSP over `connection`, whatever it is carrying.
///
/// Split from [`run`] so the handshake can be driven over
/// `lsp_server::Connection::memory()`, which is how the acceptance tests read
/// back what `initialize` declared without a subprocess or a real stdio pair.
///
/// # Errors
///
/// As [`run`].
pub fn serve(connection: &Connection) -> Result<(), ServerError> {
    serve_with(connection, None)
}

/// [`serve`], keeping each file's record in `store` between analyses
/// (`crate::records`). The long idle writes the records and frees the
/// analysis state, and the next analysis reads them back.
///
/// # Errors
///
/// As [`run`].
pub fn serve_with(
    connection: &Connection,
    store: Option<std::sync::Arc<dyn crate::Store>>,
) -> Result<(), ServerError> {
    serve_generation(connection, store, None)
}

/// [`serve_with`], as the analysis child of a front when `generation` is
/// `Some` ([`run_with`]).
fn serve_generation(
    connection: &Connection,
    store: Option<std::sync::Arc<dyn crate::Store>>,
    generation: Option<u64>,
) -> Result<(), ServerError> {
    // The footprint log's bytes are the recording's, so they stay out of the live heap the long
    // idle compares with its baseline. A server run inside another program, as a test runs it,
    // has no `nvs` to install this first.
    nvs_runtime::budget::keep_footprint_outside();
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    // Negotiated once, and what every position from here on is counted in is
    // the encoding the answer about to be sent declares rather than a second
    // reading of the same client capability: a server counting in an encoding
    // it did not declare is wrong by a little on every non-ASCII line and
    // reports no error anywhere.
    let (negotiated, declared) = initialize_result(&params);
    let encoding = encoding_of(&negotiated);
    connection.initialize_finish(id, declared)?;
    // What a child tells its front at each rest and at the long idle. A server
    // with no front has none.
    let mut under_front = generation.map(|_| UnderFront::new(&params));
    let generation = generation.unwrap_or(1);

    // This thread owns the store, which is the whole of the analysis half of
    // `rule:ide/the-server-is-synchronous`: one place holds what the client has
    // open, and it is the place that reads the channel.
    let mut documents = Documents::new();
    if let Some(store) = store {
        documents.set_store(store);
    }
    // What the client configured in `initialize`, changed later by each
    // `workspace/didChangeConfiguration` ([`crate::settings`], [`configure`]).
    // Each of these decides what this server builds, or when it builds it,
    // rather than what an answer says, so they are read here and not at a
    // request: `scope` and the root are the tree the index below is constructed
    // over, `code_lens` is whether a lens is offered at all, and `debounce` is
    // how long an edit waits before it is analysed.
    let mut settings = Settings::from_initialize(&params);
    // Where a jump to a `Core` name lands: the directory the client named, or
    // the data folder's. Named now and written at the first such jump.
    documents.set_stubs(
        settings
            .stubs
            .clone()
            .or_else(Stubs::default_dir)
            .map(Stubs::at),
    );

    // What the client is shown while the tree below is read and indexed. It
    // begins before the survey, because the survey is the first of that work,
    // and the loop ends it once no entry waits ([`Indexing`]).
    let mut indexing = Indexing::new(settings.client.work_done_progress, generation);
    if walks_tree(&settings) {
        indexing.begin(connection)?;
    }

    // Before the index, which analyses every file under the root: a file some
    // program autoloads resolves its names through that program's map, and the
    // survey is what finds the programs
    // (`rule:ide/an-open-document-is-its-own-entry-point`).
    // The tree is walked once here, and the survey and the index below both
    // read it.
    let tree = tree(&documents, settings.scope, settings.root.as_deref());
    documents.survey_tree(
        &tree,
        settings.root.as_deref().filter(|_| walks_tree(&settings)),
    );

    // The one index `rule:ide/five-features-are-one-reference-index` names,
    // held here because this is what owns the store it is built from. Empty at
    // this point at open scope — nothing is open yet — and filled by the
    // refresh below as documents arrive; under
    // `rule:ide/check-scope-defaults-to-the-workspace`'s `Workspace`, which is
    // the default, every `.nvs` file under the root the client named is
    // waiting in it, and the loop below settles them while no message waits.
    // A start on a workspace this server saw before takes the index it wrote
    // then, and only its stale entries wait ([`start_index`]).
    let mut index = start_index(&documents, &settings, tree);
    indexing.track(connection, &index)?;
    // What the index file says, as `SymbolIndex::generation` counts it. The
    // loop writes the file when the server is at rest and the two differ.
    let mut saved = index.generation();

    // The values the compiler does not derive, read from the same root the
    // index walks. No root, at open scope, is no workspace and no files.
    let mut completion_files =
        CompletionFiles::load(&settings.root.iter().cloned().collect::<Vec<_>>());
    // A client that cannot register watched files gets the server's own
    // watcher over the root, whose events arrive as the same notification on
    // the one channel the loop reads ([`Watched`]).
    // A watch that cannot be set is logged once, and the loop then checks
    // the stamps of what the index read at the long idle and before a
    // refactoring ([`SymbolIndex::moved_on_disk`]).
    let mut watch_failed = false;
    let watched = if can_watch(&params) {
        connection.sender.send(watch_files().into())?;
        None
    } else if let Some(root) = settings.root.as_deref() {
        match Watched::start(connection, root, test_watch_fails(&params)) {
            Ok(watched) => {
                watched.watch_inputs(watched_paths(&index));
                Some(watched)
            }
            Err(reason) => {
                watch_failed = true;
                log_failed_watch(connection, root, &reason)?;
                None
            }
        }
    } else {
        None
    };
    // The refactoring the stamp check let through after the changes it found,
    // so it is not checked a second time.
    let mut stamps_checked_for: Option<RequestId> = None;
    // The paths doc tags look for, which the watcher and the client are told
    // whenever the index's set of them moves.
    let mut doc_watch = DocWatch::new(&params);
    let connection = watched
        .as_ref()
        .map_or(connection, |watched| &watched.connection);
    completion_files.check(&index);
    publish_completion_files(connection, &completion_files, encoding)?;

    // The coverage reports the client keeps, read when a lens is asked for.
    let mut reports = Reports::new(settings.coverage.clone(), settings.root.clone());

    // Each open document's lens rows, held in place while its text does not
    // parse.
    let mut lens_rows = LensRows::default();

    // How many edits a command has sent, which numbers each `applyEdit`'s id.
    let mut applied: u64 = 0;

    // The edit whose analysis `nvs.lsp.debounce` is holding back, and the
    // moment it runs if nothing gets there first. `None` is a server at rest,
    // which is what it is between one burst of typing and the next.
    let mut waiting: Option<(Changed, Instant)> = None;

    // Messages already taken off the channel to look for a `$/cancelRequest`
    // ([`cancelled`]), in the order they arrived. They are read before the
    // channel, so the client's order is kept.
    let mut backlog: VecDeque<Message> = VecDeque::new();

    // Each message's work, logged when the client asked (`count.work`).
    let mut counting = settings.count_work.then(Counting::default);

    // The store's revision and the index's generation at the last turn that
    // checked whether a lens moved ([`refresh_moved_lenses`]).
    let mut lenses_at = (documents.revision(), index.generation());
    // How far the server is into its rest since the last message was taken
    // ([`Rest`]), and when, on the idle clock, that message was taken.
    let mut rest = Rest::ShortIdle;
    let mut last_work = nvs_runtime::budget::idle_clock();

    loop {
        // Every way the queue shrinks or empties ends in a turn of this loop,
        // so this one call reports each of them, and ends the run once no
        // entry waits.
        indexing.track(connection, &index)?;
        doc_watch.follow(connection, &index, watched.as_ref())?;
        // An edit's analysis has run once no keystroke waits out the debounce,
        // and its last step is to ask whether a lens moved. A keystroke inside
        // the window does no lens work.
        if waiting.is_none() && documents.revision() != lenses_at.0 {
            refresh_moved_lenses(
                connection,
                &documents,
                &index,
                &reports,
                &mut lens_rows,
                &settings,
                encoding,
                &mut lenses_at,
            )?;
        }
        // What is left of that window, and `None` for a server at rest, which
        // waits on the channel with no deadline at all.
        let left = waiting
            .as_ref()
            .map(|(_, ready)| ready.saturating_duration_since(Instant::now()));
        let message = if let Some(message) = backlog.pop_front() {
            message
        } else {
            match left {
                Some(left) => match connection.receiver.recv_timeout(left) {
                    Ok(message) => message,
                    Err(error) if error.is_timeout() => {
                        // The window elapsed with nothing behind it, so the
                        // keystroke it was waiting out was the last one.
                        if let Some((pending, _)) = waiting.take() {
                            reanalyse(
                                connection,
                                &mut backlog,
                                &mut documents,
                                &mut index,
                                &mut completion_files,
                                settings.scope,
                                encoding,
                                &pending,
                            )?;
                        }
                        continue;
                    }
                    // The reader thread is gone, which is the end this loop reached
                    // before it ever waited for anything.
                    Err(_) => return Ok(()),
                },
                // Index work is waiting, so the channel is only looked at. A
                // message that is there goes first. When none is, the results
                // whose turn has come are filed and more entries go to the
                // workers, and the loop waits for whichever comes next: a
                // message or a result. The analyses run on the workers, so an
                // answer waits for no entry's analysis. A file the watcher
                // marked queues its owner here (`SymbolIndex::revalidate`).
                None if index.revalidate(&documents) => match connection.receiver.try_recv() {
                    Ok(message) => message,
                    Err(error) if error.is_empty() => {
                        if let Some(counting) = counting.as_mut() {
                            counting.idle(connection, &index)?;
                        }
                        let more = index.advance(&documents);
                        log_panicked(connection, &mut index)?;
                        if !more {
                            settled(
                                connection,
                                &documents,
                                &mut index,
                                &mut completion_files,
                                &settings,
                                encoding,
                            )?;
                            continue;
                        }
                        let Some(results) = index.results() else {
                            continue;
                        };
                        crossbeam_channel::select! {
                            recv(connection.receiver) -> message => match message {
                                Ok(message) => message,
                                Err(_) => return Ok(()),
                            },
                            recv(results) -> done => {
                                if let Ok(done) = done {
                                    index.receive(done);
                                }
                                continue;
                            }
                        }
                    }
                    Err(_) => return Ok(()),
                },
                // At rest: nothing waits, so this is the idle period's one
                // write of the index file, when the index changed. The long
                // idle moves the index too, and writes it itself.
                None => {
                    // A revalidation found every marked file unchanged and
                    // queued nothing, so no settle ran to send the greying
                    // the marks held back (`SymbolIndex::take_unmarked`).
                    // Only a document whose publish moved is sent.
                    if index.take_unmarked() {
                        republish_dimming(
                            connection,
                            &documents,
                            &index,
                            &completion_files,
                            settings.scope,
                            encoding,
                        )?;
                    }
                    // How big a postings table grew depends on the order of
                    // the turns that changed it, so each goes back to the
                    // size its names need (`SymbolIndex::fit_postings`).
                    index.fit_postings();
                    // The backlog is empty here, and it kept the room of its
                    // longest drain. That room depends on when the client's
                    // messages arrived, so a server at rest frees it.
                    if backlog.capacity() != 0 {
                        backlog = VecDeque::new();
                    }
                    if index.generation() != saved && save_index(&index, &settings) {
                        saved = index.generation();
                    }
                    // A settle moves the index, and a lens may count what it
                    // filed.
                    if (documents.revision(), index.generation()) != lenses_at {
                        if let Some(counting) = counting.as_mut() {
                            counting.idle(connection, &index)?;
                        }
                        refresh_moved_lenses(
                            connection,
                            &documents,
                            &index,
                            &reports,
                            &mut lens_rows,
                            &settings,
                            encoding,
                            &mut lenses_at,
                        )?;
                    }
                    match rest {
                        Rest::ShortIdle => {
                            let left = (last_work + LONG_IDLE)
                                .saturating_duration_since(nvs_runtime::budget::idle_clock());
                            match connection.receiver.recv_timeout(left) {
                                Ok(message) => message,
                                Err(error) if error.is_timeout() => {
                                    // Quiet for `LONG_IDLE`: the whole analysis
                                    // state goes, and its pages go back.
                                    documents.long_idle();
                                    index.return_owned_files(&documents);
                                    index.compact();
                                    // Giving files back moves the index, so
                                    // its file is written here, not on the
                                    // next turn. The write's buffers are then
                                    // freed before the pages go back, and the
                                    // line below is logged at rest.
                                    if index.generation() != saved && save_index(&index, &settings)
                                    {
                                        saved = index.generation();
                                    }
                                    backlog = VecDeque::new();
                                    nvs_runtime::long_idle::free_caches();
                                    nvs_runtime::budget::return_freed_memory();
                                    rest = Rest::LongIdle;
                                    // The work counter frees the last message's
                                    // name first, so it dumps the blocks itself.
                                    match counting.as_mut() {
                                        Some(counting) => counting.long_idle(connection, &index)?,
                                        None => dump_blocks("blocks"),
                                    }
                                    // After the drop, so a front that replaces
                                    // this child ends one that already saved
                                    // its records and its index.
                                    if let Some(under_front) = under_front.as_ref() {
                                        under_front.long_idle(connection)?;
                                    }
                                    // No watch sees the disk, so what moved on
                                    // it is found here and taken as a
                                    // watcher's change, ahead of any message.
                                    if watch_failed
                                        && let Some(changes) = changes_of(&index.moved_on_disk(
                                            &documents,
                                            settings.scope,
                                            settings.root.as_deref(),
                                        ))
                                    {
                                        backlog.push_back(changes);
                                    }
                                    continue;
                                }
                                Err(_) => return Ok(()),
                            }
                        }
                        Rest::LongIdle => match connection.receiver.recv() {
                            Ok(message) => message,
                            Err(_) => return Ok(()),
                        },
                        Rest::Busy => match connection.receiver.recv_timeout(RETURN_AFTER) {
                            Ok(message) => message,
                            Err(error) if error.is_timeout() => {
                                // Quiet for `RETURN_AFTER`, so the work before
                                // it is over. A record keeps one copy of its
                                // file's rows with the cache, whichever thread
                                // parsed the text first. Its freed pages go
                                // back now.
                                index.share_cached_rows(&documents);
                                // A refresh that settled nothing kept the
                                // lists of its check, whose size depends on
                                // how the last change was split into turns.
                                documents.rested();
                                nvs_runtime::budget::return_freed_memory();
                                rest = Rest::Returned;
                                if let Some(counting) = counting.as_ref() {
                                    counting.rested(connection)?;
                                }
                                if let Some(under_front) = under_front.as_mut() {
                                    under_front.rested(connection)?;
                                }
                                continue;
                            }
                            Err(_) => return Ok(()),
                        },
                        Rest::Returned => {
                            let left = (last_work + SHORT_IDLE)
                                .saturating_duration_since(nvs_runtime::budget::idle_clock());
                            match connection.receiver.recv_timeout(left) {
                                Ok(message) => message,
                                Err(error) if error.is_timeout() => {
                                    // Quiet for `SHORT_IDLE`: the warm state
                                    // no open document needs goes, and so do
                                    // the workers, and their pages go back.
                                    let files = documents.idle();
                                    index.rest_workers();
                                    nvs_runtime::budget::return_freed_memory();
                                    rest = Rest::ShortIdle;
                                    if let Some(counting) = counting.as_ref() {
                                        counting.short_idle(
                                            connection,
                                            files,
                                            index.workers_running(),
                                        )?;
                                    }
                                    continue;
                                }
                                Err(_) => return Ok(()),
                            }
                        }
                    }
                }
            }
        };
        // A move of the idle clock is no work, so the rest goes on from where
        // it was, and its next wait reads the moved clock.
        if let Message::Notification(notification) = &message
            && notification.method == IDLE
        {
            skip_idle(&notification.params);
            continue;
        }
        // The test hook that ends this process as a crash does. The front sees
        // its output end with no `exit` from the editor.
        if cfg!(debug_assertions)
            && let Message::Request(request) = &message
            && request.method == child::TEST_CRASH
        {
            std::process::exit(child::CRASH_EXIT);
        }
        // A response is the client's answer to the server's own request, so
        // only a request or a notification is new work.
        if !matches!(message, Message::Response(_)) {
            rest = Rest::Busy;
            last_work = nvs_runtime::budget::idle_clock();
        }
        if let Some(counting) = counting.as_mut() {
            counting.next(connection, &index, &message)?;
        }

        match message {
            Message::Request(request) => {
                // `shutdown` is answered and then waited on: the client sends
                // `exit` next, and `shut_down` consumes it. Returning here is
                // what ends the loop — and a deferred analysis is dropped with
                // it, because a client that is leaving has no use for a
                // squiggle.
                if shut_down(connection, &mut backlog, &request)? {
                    return Ok(());
                }
                // A request the client cancelled before this thread reached it
                // gets `RequestCancelled` and no work. One already answered
                // cannot be cancelled, and its cancel is dropped below.
                if cancelled(connection, &mut backlog, &request.id) {
                    connection.sender.send(
                        Response::new_err(
                            request.id,
                            ErrorCode::RequestCanceled as i32,
                            "the client cancelled this request".to_owned(),
                        )
                        .into(),
                    )?;
                    continue;
                }
                // A refactoring writes files the index says it read. With no
                // watch, what moved on disk is taken first as a watcher's
                // change, and the request follows it once.
                if watch_failed && refactors(&request.method) {
                    if stamps_checked_for.as_ref() == Some(&request.id) {
                        stamps_checked_for = None;
                    } else if let Some(changes) = changes_of(&index.moved_on_disk(
                        &documents,
                        settings.scope,
                        settings.root.as_deref(),
                    )) {
                        stamps_checked_for = Some(request.id.clone());
                        backlog.push_front(Message::Request(request));
                        backlog.push_front(changes);
                        continue;
                    }
                }
                // A request about a document the client has edited again since
                // is about a text that no longer exists. It gets
                // `ContentModified` and no work, and the client asks again
                // about the new text if it still needs to. This is also what
                // lets the debounce merge a burst of edits: such a request
                // does not run the analysis the next edit replaces.
                if superseded(&backlog, &request) {
                    connection.sender.send(
                        Response::new_err(
                            request.id,
                            ErrorCode::ContentModified as i32,
                            "the document changed after this request".to_owned(),
                        )
                        .into(),
                    )?;
                    continue;
                }
                // An answer is about the buffer as it stands, so a request cuts
                // the window short rather than being answered off an index the
                // keystroke in it has already made stale. What the debounce
                // buys is the analysis a later keystroke makes pointless, never
                // an answer that is behind the screen.
                if let Some((pending, _)) = waiting.take() {
                    reanalyse(
                        connection,
                        &mut backlog,
                        &mut documents,
                        &mut index,
                        &mut completion_files,
                        settings.scope,
                        encoding,
                        &pending,
                    )?;
                    // The edit's last step, which the next turn takes when no
                    // request cuts the window short.
                    refresh_moved_lenses(
                        connection,
                        &documents,
                        &index,
                        &reports,
                        &mut lens_rows,
                        &settings,
                        encoding,
                        &mut lenses_at,
                    )?;
                }
                // A reader that lists or counts across files first settles the
                // waiting entries it reads ([`Wants`]), so its answer covers
                // every file the scope selects. It stops between two filed
                // results when the client cancels it or edits a document, and
                // keeps what it filed. The last stop point is after the
                // settle, before the answer.
                let wants = wants(&documents, encoding, &request);
                if !matches!(wants, Wants::Own) && index.revalidate(&documents) {
                    let mut stopped = None;
                    let mut stop = || {
                        stopped = stop_request(connection, &mut backlog, &request.id);
                        stopped.is_some()
                    };
                    let done = match &wants {
                        Wants::Names(names) => {
                            let names: Vec<&str> = names.iter().map(String::as_str).collect();
                            index.settle_names(&documents, &names, &mut stop)
                        }
                        _ => index.settle_until(&documents, &mut stop),
                    };
                    if done {
                        // A settle that emptied the queue ends as an idle
                        // turn's last one does: the workers stop, and the
                        // client hears the tree is settled.
                        if !index.revalidate(&documents) {
                            index.advance(&documents);
                            settled(
                                connection,
                                &documents,
                                &mut index,
                                &mut completion_files,
                                &settings,
                                encoding,
                            )?;
                        }
                        stopped = stop_request(connection, &mut backlog, &request.id);
                    }
                    if let Some(stopped) = stopped {
                        connection.sender.send(stopped.answer(request.id).into())?;
                        continue;
                    }
                }
                // The one request that changes what the server holds, so it is
                // answered here, where the store and the index are mutable,
                // rather than in `answer`.
                if request.method == CHECK_WORKSPACE {
                    let answered = check_workspace(
                        connection,
                        &mut documents,
                        &mut index,
                        &mut completion_files,
                        &settings,
                        encoding,
                        request.id,
                    )?;
                    connection.sender.send(answered.into())?;
                    continue;
                }
                // A command answers and also sends the client an edit, so it
                // needs the connection that `answer` does not have.
                if request.method == ExecuteCommand::METHOD {
                    let (answered, edit) =
                        execute_command(&documents, &index, &settings, encoding, request);
                    if let Some(edit) = edit {
                        applied += 1;
                        connection.sender.send(
                            Request::new(
                                RequestId::from(format!("{APPLY_EDIT}/{generation}.{applied}")),
                                ApplyWorkspaceEdit::METHOD.to_owned(),
                                ApplyWorkspaceEditParams { label: None, edit },
                            )
                            .into(),
                        )?;
                    }
                    connection.sender.send(answered.into())?;
                    continue;
                }
                // A coverage run may have written a report since the last
                // lens, and only a lens reads one.
                if request.method == CodeLensRequest::METHOD {
                    reports.refresh();
                    let answered = lenses(
                        &documents,
                        &index,
                        &reports,
                        &mut lens_rows,
                        &settings,
                        encoding,
                        request,
                    );
                    connection.sender.send(answered.into())?;
                    continue;
                }
                let answered = answer(
                    &documents,
                    &index,
                    &completion_files,
                    &settings,
                    encoding,
                    request,
                );
                connection.sender.send(answered.into())?;
            }
            Message::Notification(notification) => {
                // A cancel read here names a request this thread has already
                // answered, so there is nothing left to stop.
                if notification.method == Cancel::METHOD {
                    continue;
                }
                if notification.method == DidChangeConfiguration::METHOD {
                    // A change to the scope rebuilds the index, so the edit
                    // waiting out the debounce runs first, against the index
                    // it was made under.
                    if let Some((pending, _)) = waiting.take() {
                        reanalyse(
                            connection,
                            &mut backlog,
                            &mut documents,
                            &mut index,
                            &mut completion_files,
                            settings.scope,
                            encoding,
                            &pending,
                        )?;
                    }
                    configure(
                        connection,
                        &mut documents,
                        &mut index,
                        &mut completion_files,
                        &mut settings,
                        &mut indexing,
                        encoding,
                        notification.params,
                    )?;
                    continue;
                }
                if notification.method == DidChangeWatchedFiles::METHOD {
                    let only_sources = names_only_closed_sources(&notification.params, &documents);
                    let sources = moved_sources(
                        changed_closed_sources(
                            &notification.params,
                            &documents,
                            &index,
                            settings.scope,
                            settings.root.as_deref(),
                        ),
                        |key| {
                            index
                                .disk_content(key)
                                .filter(|&built| documents.readers_loaded(key, built))
                        },
                    );
                    // An event that names only closed sources, each with the
                    // text its record was built from, moves nothing. Every
                    // kept analysis stays current ([`moved_sources`]).
                    if only_sources && sources.is_empty() {
                        continue;
                    }
                    // A path a doc tag looked for queues again the indexed
                    // files whose tags named it, and the open documents whose
                    // analysis read it are published below.
                    let docs = changed_docs(&notification.params, &mut index, &documents);
                    // An event that names only files no analysis read, such
                    // as a Markdown file no tag names, moves nothing, so
                    // every kept analysis stays current.
                    if docs.is_none() {
                        continue;
                    }
                    // Every watched path may be one a kept analysis or a
                    // resolved key read, so the store's revision rises.
                    documents.raise();
                    let manifests = changed_manifests(&notification.params);
                    // An `nvs.toml`, an included settings file or a `.nvsx`
                    // queues again every entry whose configuration reads it.
                    // The watcher learns the inputs as they are now.
                    if changed_inputs(&notification.params, &mut index)
                        && let Some(watched) = watched.as_ref()
                    {
                        watched.watch_inputs(watched_paths(&index));
                    }
                    refresh_completion_files(
                        connection,
                        &mut completion_files,
                        &index,
                        encoding,
                        notification.params,
                    )?;
                    // A `package.toml` holds the `[[restrict]]` tables, so
                    // every open document whose analysis read it is checked
                    // again (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
                    for path in manifests {
                        let changed = Changed {
                            path: Some(path),
                            closed: None,
                            edited: false,
                        };
                        publish(
                            connection,
                            &mut documents,
                            &index,
                            &completion_files,
                            settings.scope,
                            encoding,
                            &changed,
                            Vec::new(),
                        )?;
                    }
                    // Each open document whose analysis read a path a doc tag
                    // looked for is checked again, once. An event about a
                    // folder names every document under it, because each one
                    // looked for a `package.toml` there, so only a document
                    // whose diagnostics changed is sent.
                    let readers = docs.unwrap_or_default();
                    if !readers.is_empty() {
                        publish_each(
                            connection,
                            &mut documents,
                            &index,
                            &completion_files,
                            (settings.scope, encoding),
                            readers,
                            Vec::new(),
                            Sends::Moved,
                        )?;
                    }
                    // A source file nobody has open changed on disk. It takes
                    // the path a close takes: the index marks it, and the next
                    // idle turn indexes what its change reaches
                    // (`rule:ide/one-change-graph-answers-every-caller`).
                    // Under `Workspace`, a file the index never held is an
                    // entry of its own, as a start makes it.
                    for path in sources {
                        let changed = Changed {
                            path: Some(path.clone()),
                            closed: None,
                            edited: false,
                        };
                        if settings.scope == CheckScope::Workspace {
                            index.enter(&path, settings.root.as_deref());
                        }
                        reanalyse(
                            connection,
                            &mut backlog,
                            &mut documents,
                            &mut index,
                            &mut completion_files,
                            settings.scope,
                            encoding,
                            &changed,
                        )?;
                    }
                    continue;
                }
                let Some(changed) = apply(&mut documents, encoding, notification) else {
                    continue;
                };
                if let Some(closed) = &changed.closed {
                    lens_rows.close(closed);
                }
                // A keystroke in the buffer whose analysis is already waiting
                // replaces it, and that analysis never runs — the whole of what
                // `nvs.lsp.debounce` buys. Anything else flushes it first, so
                // diagnostics still arrive in the order the edits did.
                if let Some((pending, _)) = waiting.take()
                    && !(changed.edited && pending.path == changed.path)
                {
                    reanalyse(
                        connection,
                        &mut backlog,
                        &mut documents,
                        &mut index,
                        &mut completion_files,
                        settings.scope,
                        encoding,
                        &pending,
                    )?;
                }
                // Only an edit waits. An open or a close is one deliberate
                // action whose diagnostics the developer is already looking at
                // the file for, and a zero debounce is the setting turned off
                // rather than a window of no length.
                if changed.edited && !settings.debounce.is_zero() {
                    waiting = Some((changed, Instant::now() + settings.debounce));
                } else {
                    reanalyse(
                        connection,
                        &mut backlog,
                        &mut documents,
                        &mut index,
                        &mut completion_files,
                        settings.scope,
                        encoding,
                        &changed,
                    )?;
                }
            }
            // This server sends the watchers' registrations and the doc paths'
            // unregistration, the lens refresh and the progress token's
            // creation, and no answer carries anything to act on.
            Message::Response(_) => {}
        }
    }
}

/// Whether a `$/cancelRequest` naming `id` has already arrived, and removes it
/// from `backlog` when it has.
///
/// The client sends a cancel after its request, so the cancel can only be found
/// behind it. Every message the channel already holds is moved into `backlog`
/// first, without waiting for more. The backlog is never longer than what the
/// client has sent and this thread has not handled yet.
///
/// A closed channel counts as a cancel: the client is gone, so the request has
/// nobody to answer.
fn cancelled(connection: &Connection, backlog: &mut VecDeque<Message>, id: &RequestId) -> bool {
    !drain(connection, backlog) || take_cancel(backlog, id)
}

/// Moves every message the channel holds into `backlog` without waiting, and
/// returns whether the channel is still open.
///
/// A closed channel is a client that is gone, or `nvs lsp`'s front that
/// closed this child's standard input. Each stop point that drains the channel
/// then stops its work, and the loop's next read ends the server
/// (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`). **Cost:** one
/// non-blocking read past the last message.
fn drain(connection: &Connection, backlog: &mut VecDeque<Message>) -> bool {
    loop {
        match connection.receiver.try_recv() {
            Ok(message) => backlog.push_back(message),
            Err(error) => return !error.is_disconnected(),
        }
    }
}

/// Removes a `$/cancelRequest` naming `id` from `backlog`, and returns whether
/// there was one.
fn take_cancel(backlog: &mut VecDeque<Message>, id: &RequestId) -> bool {
    let Some(at) = backlog.iter().position(|message| match message {
        Message::Notification(notification) if notification.method == Cancel::METHOD => {
            notification
                .params
                .get("id")
                .and_then(|named| serde_json::from_value::<RequestId>(named.clone()).ok())
                .is_some_and(|named| &named == id)
        }
        _ => false,
    }) else {
        return false;
    };
    backlog.remove(at);
    true
}

/// Whether `backlog` holds a `didChange` for the document `request` is about.
///
/// The client sent that edit after the request, so the request was made
/// against text the store no longer holds once the edit is applied. A request
/// that names no document is never superseded, and neither is one that carries
/// its own `text`, as `nvs/regions` may: it is about that text. [`cancelled`]
/// has already moved everything the channel holds into `backlog`.
fn superseded(backlog: &VecDeque<Message>, request: &Request) -> bool {
    let Some(uri) = document_of(&request.params) else {
        return false;
    };
    if request.params.get("text").is_some() {
        return false;
    }
    backlog.iter().any(|message| {
        matches!(message, Message::Notification(notification)
            if notification.method == DidChangeTextDocument::METHOD
                && document_of(&notification.params) == Some(uri))
    })
}

/// Why work stopped at a stop point, and the error its request is answered
/// with (`rule:ide/the-server-is-synchronous`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stopped {
    /// The client cancelled the request: `RequestCancelled`.
    Cancelled,
    /// A newer edit of a document the work read is queued: `ContentModified`.
    Modified,
}

impl Stopped {
    /// The response that answers the stopped request `id`.
    fn answer(self, id: RequestId) -> Response {
        match self {
            Self::Cancelled => Response::new_err(
                id,
                ErrorCode::RequestCanceled as i32,
                "the client cancelled this request".to_owned(),
            ),
            Self::Modified => Response::new_err(
                id,
                ErrorCode::ContentModified as i32,
                "a document this request read changed while it ran".to_owned(),
            ),
        }
    }
}

/// One stop point of the request `id`, whose work reads every file. It moves
/// what the channel holds into `backlog` without waiting, and takes nothing
/// off the order the client sent. A cancel naming `id` stops it, and so do an
/// edit of any document and a closed channel. **Cost:** one non-blocking read
/// of the channel.
fn stop_request(
    connection: &Connection,
    backlog: &mut VecDeque<Message>,
    id: &RequestId,
) -> Option<Stopped> {
    if !drain(connection, backlog) || take_cancel(backlog, id) {
        return Some(Stopped::Cancelled);
    }
    edit_queued(backlog, None).then_some(Stopped::Modified)
}

/// Whether `backlog` holds a `didChange` of the document at `path`, or of any
/// document when `path` is `None`. Such an edit outdates work that read it.
fn edit_queued(backlog: &VecDeque<Message>, path: Option<&Path>) -> bool {
    backlog.iter().any(|message| match message {
        Message::Notification(notification)
            if notification.method == DidChangeTextDocument::METHOD =>
        {
            path.is_none_or(|path| {
                notification
                    .params
                    .get("textDocument")
                    .and_then(|document| document.get("uri"))
                    .and_then(|uri| serde_json::from_value::<Uri>(uri.clone()).ok())
                    .and_then(|uri| path_of(&uri))
                    .is_some_and(|edited| edited == path)
            })
        }
        _ => false,
    })
}

/// Whether an edit of the document at `path` is queued behind the one being
/// handled, after moving what the channel holds into `backlog`. The analysis
/// the older edit owes is then not started, and the newer edit runs it, as a
/// keystroke inside the debounce window does. A closed channel outdates it
/// too, because nobody is left to read what it would publish.
fn outdated(connection: &Connection, backlog: &mut VecDeque<Message>, path: &Path) -> bool {
    !drain(connection, backlog) || edit_queued(backlog, Some(path))
}

/// The `textDocument.uri` a message's params name, if they name one.
fn document_of(params: &serde_json::Value) -> Option<&str> {
    params.get("textDocument")?.get("uri")?.as_str()
}

/// Answers `request` and waits for `exit` when `request` is `shutdown`, and
/// returns whether it was.
///
/// This is `Connection::handle_shutdown`, with three changes. `exit` is read
/// from `backlog` before the channel: [`cancelled`] can move `exit` into
/// `backlog` while it looks for a cancel, and a wait on the channel alone would
/// then never see it. A response before `exit` is skipped: it answers a request
/// this server sent, such as the progress token's creation, and the client may
/// send it after its `shutdown`. A notification before `exit` is skipped too:
/// the server's own watcher ([`crate::watcher`]) forwards each burst of disk
/// events into the same channel, so a burst can arrive after the client's
/// `shutdown`, and nothing a notification asks for is done after it.
///
/// # Errors
///
/// When a request arrives before `exit`, or no `exit` arrives within 30
/// seconds.
fn shut_down(
    connection: &Connection,
    backlog: &mut VecDeque<Message>,
    request: &Request,
) -> Result<bool, ServerError> {
    if request.method != lsp_types::request::Shutdown::METHOD {
        return Ok(false);
    }
    connection
        .sender
        .send(Response::new_ok(request.id.clone(), ()).into())?;
    loop {
        let next = match backlog.pop_front() {
            Some(message) => message,
            None => connection
                .receiver
                .recv_timeout(std::time::Duration::from_secs(30))
                .map_err(|error| format!("no `exit` after `shutdown`: {error}"))?,
        };
        match next {
            Message::Response(_) => {}
            Message::Notification(notification)
                if notification.method == lsp_types::notification::Exit::METHOD =>
            {
                return Ok(true);
            }
            Message::Notification(_) => {}
            other => {
                return Err(format!("unexpected message after `shutdown`: {other:?}").into());
            }
        }
    }
}

/// Which waiting entries of the index a request reads before it answers
/// (`rule:ide/the-server-is-synchronous`).
enum Wants {
    /// None: the request reads the open document's own analysis, or a
    /// declaration, and a waiting entry keeps its declarations.
    Own,
    /// The entries whose waiting files use or miss one of these last
    /// segments of a name, and every entry not indexed yet
    /// ([`SymbolIndex::settle_names`]).
    Names(Vec<String>),
    /// Every entry. Only a command reads the whole tree, because its engine
    /// is `nvs code`'s and plans over every file.
    Every,
}

/// What `request` reads of the waiting entries.
///
/// References, implementation, rename and the two hierarchies list or count
/// uses across files, so each reads the entries whose files use the name it
/// is about: its last segment, and its class's for a member. A method whose
/// name starts with `__` may run with no use written, such as a constructor,
/// so it reads every entry. `workspace/symbol` reads declarations alone, and
/// a moved file the `require` paths that write its name. Each of them first
/// settles the turn that indexes a file changed on disk again, because that
/// file's declarations are what moved. CodeLens and
/// `nvs/fileKinds` read none: each answers from what the index holds, and
/// [`settled`] asks the client again once the queue is empty.
fn wants(documents: &Documents, encoding: PositionEncoding, request: &Request) -> Wants {
    let item = || request.params["item"]["name"].as_str().map(str::to_owned);
    let symbol = match request.method.as_str() {
        ExecuteCommand::METHOD => return Wants::Every,
        WorkspaceSymbolRequest::METHOD => return Wants::Names(Vec::new()),
        WillRenameFiles::METHOD => {
            let Ok(params) = serde_json::from_value::<RenameFilesParams>(request.params.clone())
            else {
                return Wants::Every;
            };
            let stems = params
                .files
                .iter()
                .filter_map(|file| {
                    let path = path_of(&file.old_uri.parse().ok()?)?;
                    Some(path.file_stem()?.to_str()?.to_owned())
                })
                .collect();
            return Wants::Names(stems);
        }
        References::METHOD
        | Rename::METHOD
        | GotoImplementation::METHOD
        | TypeHierarchyPrepare::METHOD
        | CallHierarchyPrepare::METHOD => {
            let Ok(params) =
                serde_json::from_value::<TextDocumentPositionParams>(request.params.clone())
            else {
                return Wants::Own;
            };
            let Some(analysed) = documents.analysed(&params.text_document.uri) else {
                return Wants::Own;
            };
            let offset = offset_at(analysed.map.file(analysed.entry), params.position, encoding);
            // A local's uses are in its own body.
            if local_sites(&analysed, None, offset).is_some() {
                return Wants::Own;
            }
            symbol_at(&analysed, offset)
        }
        TypeHierarchySupertypes::METHOD
        | TypeHierarchySubtypes::METHOD
        | CallHierarchyIncomingCalls::METHOD
        | CallHierarchyOutgoingCalls::METHOD => item(),
        _ => return Wants::Own,
    };
    let Some(symbol) = symbol else {
        return Wants::Own;
    };
    let member = symbol.split_once("::");
    if member.is_some_and(|(_, member)| member.starts_with("__")) {
        return Wants::Every;
    }
    let mut names = vec![crate::index::short_name(&symbol).to_owned()];
    if let Some((class, _)) = member {
        names.push(crate::index::short_name(class).to_owned());
    }
    Wants::Names(names)
}

/// The index file of the workspace the client named ([`index_file_of`]).
/// `None` without a root or a writable folder, and at a scope other than
/// `Workspace`, whose tree is the open documents.
fn index_file(settings: &Settings) -> Option<PathBuf> {
    if settings.scope != CheckScope::Workspace {
        return None;
    }
    index_file_of(settings.root.as_deref()?)
}

/// Whether the index `settings` select is built from a tree under a root, which
/// is the work [`Indexing`] shows. Under `Open` the tree is the open documents,
/// which is no work worth a status.
fn walks_tree(settings: &Settings) -> bool {
    settings.scope == CheckScope::Workspace && settings.root.is_some()
}

/// The session's index at start over `tree`, the entry points [`tree`]
/// walked: the one [`index_file`] kept, with only its stale
/// entries waiting, or a planned one where there is no valid file. Its
/// waiting entries are analysed on worker threads.
fn start_index(
    documents: &Documents,
    settings: &Settings,
    tree: Vec<(PathBuf, i32)>,
) -> SymbolIndex {
    let root = settings.root.as_deref();
    let mut index = match index_file(settings) {
        Some(file) => SymbolIndex::load_from_tree(documents, settings.scope, root, &file, tree),
        None => SymbolIndex::planned_tree(tree),
    };
    // The editor surveyed before the load, through its open buffers, so it
    // keeps no stored lender.
    drop(index.take_lenders());
    index.rests();
    index.use_workers(0);
    if index.pending().is_empty() {
        index.read_project(root);
    }
    index
}

/// Writes `index` to [`index_file`], and returns whether it did. A failure
/// writes nothing, and the next idle period tries again.
fn save_index(index: &SymbolIndex, settings: &Settings) -> bool {
    let (Some(file), Some(root)) = (index_file(settings), settings.root.as_deref()) else {
        return false;
    };
    let Some(dir) = file.parent() else {
        return false;
    };
    nvs_config::data::create_private_root(dir).is_ok() && index.save_to(&file, root).is_ok()
}

/// How the line starts that the server logs when it cannot watch the
/// workspace root itself. The folder and the reason follow.
pub const WATCH_FAILED: &str = "nvs lsp: cannot watch the folder";

/// Logs once that the watch of `root` could not be set, and why, as a
/// warning in the client's log and on standard error.
///
/// # Errors
///
/// When the connection is gone.
fn log_failed_watch(connection: &Connection, root: &Path, reason: &str) -> Result<(), ServerError> {
    let message = format!(
        "{WATCH_FAILED} {}: {reason}. Changes on disk are checked when the server is idle \
         and before a refactoring.",
        root.display()
    );
    let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("{message}\n").as_bytes());
    connection.sender.send(
        Notification::new(
            lsp_types::notification::LogMessage::METHOD.to_owned(),
            lsp_types::LogMessageParams {
                typ: lsp_types::MessageType::WARNING,
                message,
            },
        )
        .into(),
    )?;
    Ok(())
}

/// Whether a request with `method` is a refactoring: a rename, a moved file
/// or a command, each of which edits files the index read.
fn refactors(method: &str) -> bool {
    matches!(
        method,
        Rename::METHOD | WillRenameFiles::METHOD | ExecuteCommand::METHOD
    )
}

/// Whether a debug build's test asked the watch to fail, with
/// `initializationOptions.test.watchFails`. Always `false` in a release build.
fn test_watch_fails(params: &InitializeParams) -> bool {
    cfg!(debug_assertions)
        && params
            .initialization_options
            .as_ref()
            .and_then(|options| options.pointer("/test/watchFails"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
}

/// A `workspace/didChangeWatchedFiles` that reports each path in `paths` as
/// changed, the notification a watcher would have sent for them. `None` when
/// no path is left once each is made a URI.
fn changes_of(paths: &[PathBuf]) -> Option<Message> {
    let changes: Vec<lsp_types::FileEvent> = paths
        .iter()
        .filter_map(|path| {
            Some(lsp_types::FileEvent {
                uri: uri_of(path)?,
                typ: if path.exists() {
                    lsp_types::FileChangeType::CHANGED
                } else {
                    lsp_types::FileChangeType::DELETED
                },
            })
        })
        .collect();
    (!changes.is_empty()).then(|| {
        Message::Notification(Notification::new(
            DidChangeWatchedFiles::METHOD.to_owned(),
            DidChangeWatchedFilesParams { changes },
        ))
    })
}

/// Logs each entry whose analysis panicked on a worker, with its path, to
/// stderr and as a `window/logMessage` error. The index skips the entry until
/// its file changes.
///
/// # Errors
///
/// When the connection is gone.
fn log_panicked(connection: &Connection, index: &mut SymbolIndex) -> Result<(), ServerError> {
    for entry in index.take_panicked() {
        let message = format!(
            "the analysis of {} panicked on a worker; the file is skipped until it changes",
            entry.display()
        );
        let _ =
            std::io::Write::write_all(&mut std::io::stderr(), format!("{message}\n").as_bytes());
        connection.sender.send(
            Notification::new(
                lsp_types::notification::LogMessage::METHOD.to_owned(),
                lsp_types::LogMessageParams {
                    typ: lsp_types::MessageType::ERROR,
                    message,
                },
            )
            .into(),
        )?;
    }
    Ok(())
}

/// What follows once the index has no entry waiting: the completion files are
/// checked against the whole index, the client is told the file kinds may have
/// changed. Whether a lens moved is the next turn's, which finds nothing
/// waiting ([`refresh_moved_lenses`]). Then the record of each file the
/// settle checked whose text is the disk's is written
/// ([`Documents::save_settled`]).
///
/// # Errors
///
/// When the connection is gone.
fn settled(
    connection: &Connection,
    documents: &Documents,
    index: &mut SymbolIndex,
    completion_files: &mut CompletionFiles,
    settings: &Settings,
    encoding: PositionEncoding,
) -> Result<(), ServerError> {
    index.read_project(settings.root.as_deref());
    if completion_files.check(index) {
        publish_completion_files(connection, completion_files, encoding)?;
    }
    republish_dimming(
        connection,
        documents,
        index,
        completion_files,
        settings.scope,
        encoding,
    )?;
    connection
        .sender
        .send(Notification::new(file_kinds::CHANGED.to_owned(), ()).into())?;
    // Last, so the client waits on no disk write.
    documents.save_settled();
    Ok(())
}

/// Asks the client for its lenses again when one of them moved.
///
/// `at` is the store's revision and the index's generation when this last
/// ran, and nothing is done when neither moved since. The loop calls this
/// after an edit's analysis and on a turn at rest, which follows a settle.
/// Each open document the client was sent lenses for is answered again, and
/// the client is asked to fetch its lenses only when one answer's hash is not
/// the one last sent ([`LensRows::sent_moved`]). A body edit moves no lens, so
/// it sends no refresh, and a new method sends one. **Cost:** one lens answer
/// per open document with lenses, after each edit's analysis and each settle.
///
/// # Errors
///
/// When the connection is gone.
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's own state, handed over field by field as `publish` takes it"
)]
fn refresh_moved_lenses(
    connection: &Connection,
    documents: &Documents,
    index: &SymbolIndex,
    reports: &Reports,
    lens_rows: &mut LensRows,
    settings: &Settings,
    encoding: PositionEncoding,
    at: &mut (u64, u64),
) -> Result<(), ServerError> {
    let now = (documents.revision(), index.generation());
    if now == *at {
        return Ok(());
    }
    *at = now;
    if !settings.code_lens || !settings.client.refresh_lenses {
        return Ok(());
    }
    let mut moved = false;
    for uri in lens_rows.asked() {
        let answer = lens_answer(
            documents, index, reports, lens_rows, settings, encoding, &uri,
        );
        moved |= lens_rows.sent_moved(&uri, answer.as_deref());
    }
    if moved {
        connection.sender.send(
            Request::new(
                RequestId::from(REFRESH_LENSES.to_owned()),
                CodeLensRefresh::METHOD.to_owned(),
                (),
            )
            .into(),
        )?;
    }
    Ok(())
}

/// Publishes each open document again from the analysis it keeps, once the
/// index has settled. The dimming greys a public declaration only over a
/// settled index ([`SymbolIndex::dimmed`]), so without this a hint would wait
/// for the next edit. Nothing is analysed: a document with no kept analysis of
/// its version is skipped, and its next publish covers it. A document whose
/// version and diagnostics hash as the last ones sent for it is not sent again
/// ([`Documents::sent_moved`]), so a settle sends only what changed. **Cost:**
/// one pass over the kept diagnostics, one [`SymbolIndex::dimmed`] and one
/// hash of the diagnostics per open document, per settle, and 32 bytes per
/// open document.
///
/// # Errors
///
/// As [`publish`].
fn republish_dimming(
    connection: &Connection,
    documents: &Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    scope: CheckScope,
    encoding: PositionEncoding,
) -> Result<(), ServerError> {
    if scope != CheckScope::Workspace {
        return Ok(());
    }
    let uris: Vec<Uri> = documents
        .iter()
        .map(|document| document.uri().clone())
        .collect();
    for uri in uris {
        let Some(path) = path_of(&uri) else {
            continue;
        };
        if documents.stubs().is_some_and(|stubs| stubs.holds(&path)) {
            continue;
        }
        let Some(analysed) = documents.analysed(&uri) else {
            continue;
        };
        let mut diagnostics = for_document(&analysed, completion_files, Phases::Gated, encoding);
        diagnostics.extend(dimming(&index.dimmed(&path), scope, &analysed, encoding));
        let version = Some(analysed.version);
        if documents.sent_moved(&uri, sent_digest(version, &diagnostics)) {
            send(connection, &uri, version, diagnostics)?;
        }
    }
    Ok(())
}

/// The hash of one publish: its version and its diagnostics as the wire
/// carries them. Two publishes with one hash show the client the same thing.
fn sent_digest(version: Option<i32>, diagnostics: &[lsp_types::Diagnostic]) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&version.unwrap_or(-1).to_le_bytes());
    // Writing into a hasher cannot fail, and a diagnostic always serializes.
    let _ = serde_json::to_writer(&mut hasher, diagnostics);
    hasher.finalize()
}

/// Analyses what `changed` made stale and publishes for every open document on
/// that list, which is the work one document-sync notification owes and the work
/// `nvs.lsp.debounce` defers.
///
/// The index is refreshed for every edit and not just for the documents
/// [`publish`] re-analyses: a file nobody has open is still a file a reference
/// list has to be right about, which is where the index stops being the document
/// server `rule:ide/an-open-document-is-its-own-entry-point` describes. The
/// refresh analyses the open documents now and queues every other entry, which
/// the main loop settles while no message waits. Before
/// the publish because that one takes the store mutably, and on this thread
/// nothing reads the index in between. The refresh's analyses of open
/// documents go to the publish, which sends from them instead of analysing the
/// same versions again. The completion files are checked
/// against the refreshed index, and published only when that check found
/// something different.
///
/// An edit whose document the client edited again since is a stop point of
/// its own (`rule:ide/the-server-is-synchronous`): an edit already queued
/// behind it when it is reached starts no analysis, and one that arrives
/// while the refresh runs stops it before the publish. The newer edit
/// refreshes the same path and publishes, as a keystroke inside the debounce
/// window does. An open or a close is never skipped.
///
/// # Errors
///
/// As [`publish`].
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's own state, handed over field by field as `publish` takes it"
)]
fn reanalyse(
    connection: &Connection,
    backlog: &mut VecDeque<Message>,
    documents: &mut Documents,
    index: &mut SymbolIndex,
    completion_files: &mut CompletionFiles,
    scope: CheckScope,
    encoding: PositionEncoding,
    changed: &Changed,
) -> Result<(), ServerError> {
    let overtaken = |backlog: &mut VecDeque<Message>| {
        changed.edited
            && changed
                .path
                .as_deref()
                .is_some_and(|path| outdated(connection, backlog, path))
    };
    if overtaken(backlog) {
        return Ok(());
    }
    let mut analysed = Vec::new();
    if let Some(path) = &changed.path {
        // First, because both analyses below borrow what it finds.
        documents.resurvey(path);
        analysed = index.refresh(documents, path).analysed;
        if completion_files.check(index) {
            publish_completion_files(connection, completion_files, encoding)?;
        }
    }
    if overtaken(backlog) {
        return Ok(());
    }
    publish(
        connection,
        documents,
        index,
        completion_files,
        scope,
        encoding,
        changed,
        analysed,
    )
}

/// Applies one `workspace/didChangeConfiguration`, and rebuilds what the change
/// made stale.
///
/// A new scope surveys and indexes the new tree, the way `initialize` does, and
/// publishes every open document again, because the unused-member dimming is
/// silent at one scope and not at the other. A new lens setting asks the client
/// to fetch its lenses again, when it said it can be asked. A payload that will
/// not deserialize is dropped, as [`apply`] drops one.
///
/// What it spends is what the same `initialize` spends, and only when the scope
/// changed: one survey and one index over the tree the new scope selects, which
/// replaces the old index rather than adding to it. The client is shown that
/// rebuild as it is shown the one at start, as a fresh run of [`Indexing`].
///
/// # Errors
///
/// As [`publish`].
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's own state, handed over field by field as `publish` takes it"
)]
fn configure(
    connection: &Connection,
    documents: &mut Documents,
    index: &mut SymbolIndex,
    completion_files: &mut CompletionFiles,
    settings: &mut Settings,
    indexing: &mut Indexing,
    encoding: PositionEncoding,
    params: serde_json::Value,
) -> Result<(), ServerError> {
    let Ok(params) = serde_json::from_value::<DidChangeConfigurationParams>(params) else {
        return Ok(());
    };
    let changed = settings.change(&params.settings);
    if changed.scope {
        if walks_tree(settings) {
            indexing.begin(connection)?;
        }
        let tree = tree(documents, settings.scope, settings.root.as_deref());
        documents.survey_tree(
            &tree,
            settings.root.as_deref().filter(|_| walks_tree(settings)),
        );
        *index = start_index(documents, settings, tree);
        indexing.track(connection, index)?;
        if completion_files.check(index) {
            publish_completion_files(connection, completion_files, encoding)?;
        }
        let open: Vec<PathBuf> = documents
            .iter()
            .filter_map(|document| document.path().map(Path::to_path_buf))
            .collect();
        for path in open {
            let every = Changed {
                path: Some(path),
                closed: None,
                edited: false,
            };
            publish(
                connection,
                documents,
                index,
                completion_files,
                settings.scope,
                encoding,
                &every,
                Vec::new(),
            )?;
        }
    }
    if (changed.scope || changed.code_lens) && settings.client.refresh_lenses {
        connection.sender.send(
            Request::new(
                RequestId::from(REFRESH_LENSES.to_owned()),
                CodeLensRefresh::METHOD.to_owned(),
                (),
            )
            .into(),
        )?;
    }
    if changed.inlay_hints && settings.client.refresh_hints {
        connection.sender.send(
            Request::new(
                RequestId::from(REFRESH_HINTS.to_owned()),
                InlayHintRefreshRequest::METHOD.to_owned(),
                (),
            )
            .into(),
        )?;
    }
    Ok(())
}

/// How long the server waits at rest, after a message, before it gives the
/// memory that message's work freed back to the system.
///
/// mimalloc gives a freed page back only when the thread that freed it
/// allocates or collects again, and a server at rest does neither. On Linux,
/// after a walk of `bun nv lsp-start --copies 16` closed some files, the
/// server kept about 130 MB of freed pages until the next walk. Half a second
/// is longer than the gap between two keystrokes, so typing and a run of
/// requests never wait for the collect. **Cost:** one pass over this
/// thread's heap per quiet period after work, about 5 ms on that tree's
/// 900 MB, and nothing while the server is busy or already at rest.
const RETURN_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// How long the server waits with no message before it frees its warm state:
/// `rule:programs/memory-comes-back-to-its-baseline`'s short idle. It frees
/// the parse and checked output of every file no open document's program
/// reads ([`Documents::idle`]), stops the workers, and gives the freed pages
/// back. It is measured on the idle clock
/// ([`nvs_runtime::budget::idle_clock`]), which [`IDLE`] moves.
/// **Cost:** one wake per quiet period, and the next analysis parses and
/// checks again each file it reads that the idle freed.
const SHORT_IDLE: std::time::Duration = std::time::Duration::from_secs(30);

/// How long, after the last message, the server rests before it frees its
/// whole analysis state ([`Documents::long_idle`]) and the messages it set
/// aside, writes the index file the long idle moved, and gives the freed pages
/// back. What stays is a function of the tree and the open buffers, so the
/// live heap after it is the same whatever ran before, and the line it logs is
/// read at rest: no write of the index is still in flight then. **Cost:** one
/// more wake per quiet period, and the next analysis parses and checks each
/// file it reads again.
const LONG_IDLE: std::time::Duration = std::time::Duration::from_secs(600);

/// Under the `blocks` feature with `NVS_BLOCKS_DIR` set, writes every live
/// block to the next `<prefix>-<n>.txt` there, from 0. The child writes
/// `blocks` at each long idle and before its rest line, and the front writes
/// `front-blocks` before each of its own rest lines (`front::AT_REST`).
/// `bun nv lsp-start --blocks` diffs two of them, to name the owner of a step
/// between two rests. Otherwise nothing.
#[cfg_attr(
    feature = "blocks",
    expect(
        clippy::print_stderr,
        reason = "a diagnostic build's dump that fails says so where its reader looks"
    )
)]
pub(crate) fn dump_blocks(prefix: &str) {
    #[cfg(feature = "blocks")]
    if let Some(dir) = std::env::var_os("NVS_BLOCKS_DIR") {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::path::PathBuf::from(dir).join(format!("{prefix}-{n}.txt"));
        if let Err(error) = nvs_runtime::blocks::dump(&path) {
            eprintln!("nvs lsp: no block dump at {}: {error}", path.display());
        }
    }
    #[cfg(not(feature = "blocks"))]
    let _ = prefix;
}

/// The notification that moves the server's idle clock forward by
/// `{"seconds": N}`, so a test or a probe reaches an idle time without
/// waiting for it. It is no work: the rest goes on from where it was.
/// Only the editor that started the server can send it.
pub const IDLE: &str = "nvs/idle";

/// How far a server is into its rest since it took its last message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest {
    /// A message was taken, and its freed pages are not back yet.
    Busy,
    /// The freed pages went back ([`RETURN_AFTER`]), and the short idle is
    /// next.
    Returned,
    /// The short idle freed the warm state ([`SHORT_IDLE`]), and the long idle
    /// is next.
    ShortIdle,
    /// The long idle freed the whole analysis state ([`LONG_IDLE`]). Nothing
    /// more happens until a message arrives.
    LongIdle,
}

/// Moves the idle clock forward by the `seconds` an [`IDLE`] notification
/// names. A notification without a whole number of seconds moves nothing.
fn skip_idle(params: &serde_json::Value) {
    if let Some(seconds) = params.get("seconds").and_then(serde_json::Value::as_u64) {
        nvs_runtime::budget::skip_idle_time(std::time::Duration::from_secs(seconds));
    }
}

/// The start of the id of each `workspace/applyEdit` a command sends. Its
/// answer is read and dropped: an edit the client did not apply shows as an
/// unchanged buffer, and the client says why itself.
const APPLY_EDIT: &str = "nvs/apply-edit";

/// The id of the lens refresh [`configure`] sends. Every refresh reuses it,
/// since its answer is read and dropped.
const REFRESH_LENSES: &str = "nvs/refresh-lenses";

/// The id of the inlay hint refresh [`configure`] sends, reused for the same
/// reason as [`REFRESH_LENSES`].
const REFRESH_HINTS: &str = "nvs/refresh-hints";

/// The method name `nvs.checkWorkspace` sends: one workspace pass, on demand
/// (`rule:ide/check-scope-defaults-to-the-workspace`).
///
/// Namespaced for [`crate::redactions::METHOD`]'s reason: it is not LSP's.
const CHECK_WORKSPACE: &str = "nvs/checkWorkspace";

/// `nvs/checkWorkspace` — the survey and the index rebuilt over every `.nvs`
/// file under the workspace root, whatever `nvs.check.scope` says.
///
/// The setting is not changed. Later edits refresh the files they reach, and the
/// files this pass added stay in the index until the server restarts. The
/// unused-member dimming stays silent under `"open"`, because one pass is not a
/// promise that the index stays whole. The answer is how many files the index
/// holds, so a client can tell the user what the pass did. With no workspace
/// root the pass indexes the open documents alone, as `SymbolIndex::build` does.
///
/// # Errors
///
/// As [`publish`].
fn check_workspace(
    connection: &Connection,
    documents: &mut Documents,
    index: &mut SymbolIndex,
    completion_files: &mut CompletionFiles,
    settings: &Settings,
    encoding: PositionEncoding,
    id: RequestId,
) -> Result<Response, ServerError> {
    let root = settings.root.as_deref();
    documents.survey(CheckScope::Workspace, root);
    *index = SymbolIndex::planned(documents, CheckScope::Workspace, root);
    index.rests();
    index.use_workers(0);
    index.settle(documents);
    index.read_project(root);
    if completion_files.check(index) {
        publish_completion_files(connection, completion_files, encoding)?;
    }
    Ok(Response::new_ok(id, index.len()))
}

/// The response to one request.
///
/// The seam every request slice lands an arm in, and the one place a method
/// name is matched. Three outcomes and no fourth: an arm's answer, a refusal
/// for a method outside `rule:ide/the-request-set-is-closed`'s list, and
/// `InvalidParams` for one inside it whose payload will not deserialize —
/// which is a client sending something other than what the handshake agreed,
/// and is worth saying rather than answering as if the document were empty.
///
/// [`crate::suite`]'s own `answer` is the same seam for a `.lspt` case, and the
/// two share what does the work rather than the dispatch: a case names its
/// request in a `--REQUEST--` line and never a method string, and it holds no
/// `RequestId` to answer with.
fn answer(
    documents: &Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    settings: &Settings,
    encoding: PositionEncoding,
    request: Request,
) -> Response {
    let Request { id, method, params } = request;

    match method.as_str() {
        DocumentSymbolRequest::METHOD => {
            match serde_json::from_value::<DocumentSymbolParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    document_symbol(documents, encoding, &params.text_document.uri),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        FoldingRangeRequest::METHOD => match serde_json::from_value::<FoldingRangeParams>(params) {
            Ok(params) => Response::new_ok(id, folding_range(documents, &params.text_document.uri)),
            Err(error) => unreadable(id, &method, &error),
        },
        SemanticTokensFullRequest::METHOD => {
            match serde_json::from_value::<SemanticTokensParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    semantic_tokens(documents, encoding, &params.text_document.uri),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        SemanticTokensFullDeltaRequest::METHOD => {
            match serde_json::from_value::<SemanticTokensDeltaParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    semantic_tokens_delta(
                        documents,
                        encoding,
                        &params.text_document.uri,
                        &params.previous_result_id,
                    ),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        SemanticTokensRangeRequest::METHOD => {
            match serde_json::from_value::<SemanticTokensRangeParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    semantic_tokens_range(
                        documents,
                        encoding,
                        &params.text_document.uri,
                        params.range,
                    ),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        GotoDefinition::METHOD => match serde_json::from_value::<GotoDefinitionParams>(params) {
            Ok(params) => Response::new_ok(
                id,
                definition(documents, completion_files, encoding, &params),
            ),
            Err(error) => unreadable(id, &method, &error),
        },
        // The same parameters as `definition`: LSP declares one position shape
        // for all three of these, and `lsp_types` spells the other two as
        // aliases of this one rather than as types of their own.
        GotoTypeDefinition::METHOD => {
            match serde_json::from_value::<GotoDefinitionParams>(params) {
                Ok(params) => Response::new_ok(id, type_definition(documents, encoding, &params)),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        GotoImplementation::METHOD => {
            match serde_json::from_value::<GotoDefinitionParams>(params) {
                Ok(params) => {
                    Response::new_ok(id, implementation(documents, index, encoding, &params))
                }
                Err(error) => unreadable(id, &method, &error),
            }
        }
        HoverRequest::METHOD => match serde_json::from_value::<HoverParams>(params) {
            Ok(params) => {
                Response::new_ok(id, hover(documents, completion_files, encoding, &params))
            }
            Err(error) => unreadable(id, &method, &error),
        },
        SignatureHelpRequest::METHOD => {
            match serde_json::from_value::<SignatureHelpParams>(params) {
                Ok(params) => Response::new_ok(id, signature_help(documents, encoding, &params)),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        Completion::METHOD => match serde_json::from_value::<CompletionParams>(params) {
            Ok(params) => Response::new_ok(
                id,
                completion(
                    documents,
                    index,
                    completion_files,
                    settings,
                    encoding,
                    &params,
                ),
            ),
            Err(error) => unreadable(id, &method, &error),
        },
        ResolveCompletionItem::METHOD => match serde_json::from_value::<CompletionItem>(params) {
            Ok(item) => Response::new_ok(id, card::resolve(documents, item)),
            Err(error) => unreadable(id, &method, &error),
        },
        InlayHintRequest::METHOD => match serde_json::from_value::<InlayHintParams>(params) {
            Ok(params) => Response::new_ok(id, inlay_hints(documents, settings, encoding, &params)),
            Err(error) => unreadable(id, &method, &error),
        },
        SelectionRangeRequest::METHOD => {
            match serde_json::from_value::<SelectionRangeParams>(params) {
                Ok(params) => Response::new_ok(id, selection_range(documents, encoding, &params)),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        DocumentLinkRequest::METHOD => match serde_json::from_value::<DocumentLinkParams>(params) {
            Ok(params) => Response::new_ok(
                id,
                document_link(documents, encoding, &params.text_document.uri),
            ),
            Err(error) => unreadable(id, &method, &error),
        },
        CodeActionRequest::METHOD => match serde_json::from_value::<CodeActionParams>(params) {
            Ok(params) => Response::new_ok(
                id,
                code_actions(documents, index, completion_files, encoding, &params),
            ),
            Err(error) => unreadable(id, &method, &error),
        },
        References::METHOD => match serde_json::from_value::<ReferenceParams>(params) {
            Ok(params) => Response::new_ok(id, references(documents, index, encoding, &params)),
            Err(error) => unreadable(id, &method, &error),
        },
        WorkspaceSymbolRequest::METHOD => {
            match serde_json::from_value::<WorkspaceSymbolParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    WorkspaceSymbolResponse::Nested(workspace_symbols(
                        index,
                        encoding,
                        &params.query,
                    )),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        PrepareRenameRequest::METHOD => {
            match serde_json::from_value::<TextDocumentPositionParams>(params) {
                Ok(params) => match prepare_rename(documents, index, encoding, &params) {
                    Ok(range) => Response::new_ok(id, range),
                    Err(message) => refused(id, message),
                },
                Err(error) => unreadable(id, &method, &error),
            }
        }
        Rename::METHOD => match serde_json::from_value::<RenameParams>(params) {
            Ok(params) => match rename_symbol(documents, index, settings, encoding, &params) {
                Ok(edit) => Response::new_ok(id, edit),
                Err(message) => refused(id, message),
            },
            Err(error) => unreadable(id, &method, &error),
        },
        WillRenameFiles::METHOD => match serde_json::from_value::<RenameFilesParams>(params) {
            Ok(params) => {
                Response::new_ok(id, will_rename_files(documents, index, encoding, &params))
            }
            Err(error) => unreadable(id, &method, &error),
        },
        DocumentHighlightRequest::METHOD => {
            match serde_json::from_value::<DocumentHighlightParams>(params) {
                Ok(params) => {
                    Response::new_ok(id, document_highlight(documents, index, encoding, &params))
                }
                Err(error) => unreadable(id, &method, &error),
            }
        }
        TypeHierarchyPrepare::METHOD => {
            match serde_json::from_value::<TypeHierarchyPrepareParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    prepare_type_hierarchy(documents, index, encoding, &params),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        TypeHierarchySupertypes::METHOD => {
            match serde_json::from_value::<TypeHierarchySupertypesParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    hierarchy_items(documents, &index.supertypes(&params.item.name), encoding),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        TypeHierarchySubtypes::METHOD => {
            match serde_json::from_value::<TypeHierarchySubtypesParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    hierarchy_items(documents, &index.subtypes(&params.item.name), encoding),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        CallHierarchyPrepare::METHOD => {
            match serde_json::from_value::<CallHierarchyPrepareParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    prepare_call_hierarchy(documents, index, encoding, &params),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        CallHierarchyIncomingCalls::METHOD => {
            match serde_json::from_value::<CallHierarchyIncomingCallsParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    call_edges(
                        documents,
                        index,
                        encoding,
                        &calls::incoming(index, &params.item.name),
                    )
                    .into_iter()
                    .map(|(from, from_ranges)| CallHierarchyIncomingCall { from, from_ranges })
                    .collect::<Vec<_>>(),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        CallHierarchyOutgoingCalls::METHOD => {
            match serde_json::from_value::<CallHierarchyOutgoingCallsParams>(params) {
                Ok(params) => Response::new_ok(
                    id,
                    call_edges(
                        documents,
                        index,
                        encoding,
                        &calls::outgoing(index, &params.item.name),
                    )
                    .into_iter()
                    .map(|(to, from_ranges)| CallHierarchyOutgoingCall { to, from_ranges })
                    .collect::<Vec<_>>(),
                ),
                Err(error) => unreadable(id, &method, &error),
            }
        }
        redactions::METHOD => match serde_json::from_value::<TextDocumentIdentifier>(params) {
            Ok(document) => {
                Response::new_ok(id, redaction_ranges(documents, encoding, &document.uri))
            }
            Err(error) => unreadable(id, &method, &error),
        },
        regions::METHOD => match regions::Params::from_value(params) {
            Ok(params) => Response::new_ok(id, template_regions(documents, encoding, &params)),
            Err(error) => unreadable(id, &method, &error),
        },
        imports::METHOD => match imports::Params::from_value(params) {
            Ok(params) => Response::new_ok(id, imports_in(documents, encoding, &params)),
            Err(error) => unreadable(id, &method, &error),
        },
        imports::EDITS_METHOD => match imports::EditsParams::from_value(params) {
            Ok(params) => Response::new_ok(id, import_edits(documents, index, encoding, &params)),
            Err(error) => unreadable(id, &method, &error),
        },
        file_kinds::METHOD => match file_kinds::Params::from_value(params) {
            Ok(Some(params)) => Response::new_ok(
                id,
                file_kinds::delta(index, &mut documents.file_kinds_sent(), params.since),
            ),
            Ok(None) => Response::new_ok(id, file_kinds::answer(index)),
            Err(error) => unreadable(id, &method, &error),
        },
        directives::METHOD => match directives::Params::from_value(params) {
            Ok(params) => Response::new_ok(
                id,
                directives::complete(&params.text, params.position, encoding),
            ),
            Err(error) => unreadable(id, &method, &error),
        },
        _ => Response::new_err(
            id,
            ErrorCode::MethodNotFound as i32,
            format!("`{method}` is not answered by this server"),
        ),
    }
}

/// `InvalidParams`, for a request on the list whose payload will not read.
///
/// One place rather than one per arm: every arm can fail this way, and what a
/// person is shown should not depend on which request it was.
fn unreadable(id: RequestId, method: &str, error: &serde_json::Error) -> Response {
    Response::new_err(
        id,
        ErrorCode::InvalidParams as i32,
        format!("`{method}` carried parameters this server could not read: {error}"),
    )
}

/// `RequestFailed`, for a request the server understood and will not carry
/// out, with the message the editor shows the developer.
///
/// A rename that would break code is answered this way and never with an
/// empty edit: an editor applies an empty edit silently, and the developer
/// would not learn why nothing changed.
fn refused(id: RequestId, message: String) -> Response {
    Response::new_err(id, ErrorCode::RequestFailed as i32, message)
}

/// `textDocument/documentSymbol` — the outline of one open document.
///
/// A document this server has nothing open for answers an empty outline rather
/// than an error: the client asked what is in a file, and "nothing this server
/// knows of" is an answer to that. The walk itself is [`symbols::for_document`],
/// which the `.lspt` suite calls too, so what an editor draws and what a case
/// freezes cannot drift apart.
fn document_symbol(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
) -> DocumentSymbolResponse {
    let outline = documents.analysed(uri).map_or_else(Vec::new, |analysed| {
        symbols::for_document(&analysed, encoding)
    });
    // `Nested` and never `Flat`: the outline is a tree and `SymbolInformation`
    // would flatten a class's members out beside it.
    DocumentSymbolResponse::Nested(outline)
}

/// `textDocument/foldingRange` — where one open document collapses.
///
/// Empty for a document this server has nothing open for, on
/// [`document_symbol`]'s terms. The walk is [`folding::for_document`], which
/// the `.lspt` suite calls too, so what an editor folds and what a case freezes
/// cannot drift apart.
fn folding_range(documents: &Documents, uri: &Uri) -> Vec<FoldingRange> {
    documents
        .analysed(uri)
        .map_or_else(Vec::new, |analysed| folding::for_document(&analysed))
}

/// `textDocument/semanticTokens/full` — what every name in one open document
/// is.
///
/// An empty answer rather than `null` for a document this server has nothing
/// open for, on [`document_symbol`]'s terms. The answer is kept under its
/// `result_id` until the next one for the same document, so a
/// `semanticTokens/full/delta` request sends only what changed
/// ([`semantic_tokens_delta`]).
fn semantic_tokens(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
) -> SemanticTokensResult {
    let data = tokens_of(documents, encoding, uri);
    SemanticTokensResult::Tokens(SemanticTokens {
        result_id: documents.keep_tokens(uri, &data),
        data,
    })
}

/// Every token of one open document, and none for a document that is not open.
///
/// The walk is [`semantic::for_document`], which the `.lspt` suite calls too, so
/// what an editor colours and what a case freezes cannot drift apart. The full,
/// range and delta answers all read it, so the three cannot disagree.
fn tokens_of(documents: &Documents, encoding: PositionEncoding, uri: &Uri) -> Vec<SemanticToken> {
    documents.analysed(uri).map_or_else(Vec::new, |analysed| {
        semantic::for_document(&analysed, encoding, &[])
    })
}

/// `textDocument/semanticTokens/full/delta`: the edit that turns the answer
/// sent under `previous` into the current one.
///
/// The edit is the one run of tokens between the longest common start and the
/// longest common end of the two answers. A typed character moves the tokens
/// after it on its own line only, since a token's line and start are relative
/// to the token before it, so the run is short. When the answer under
/// `previous` is no longer kept, the whole answer is sent. **Cost:** one token
/// array per open document, kept until the next answer replaces it or the
/// document closes.
fn semantic_tokens_delta(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
    previous: &str,
) -> SemanticTokensFullDeltaResult {
    let data = tokens_of(documents, encoding, uri);
    let before = documents.tokens_since(uri, previous);
    let result_id = documents.keep_tokens(uri, &data);
    match before {
        Some(before) => SemanticTokensFullDeltaResult::TokensDelta(SemanticTokensDelta {
            result_id,
            edits: token_edits(&before, &data),
        }),
        None => SemanticTokensFullDeltaResult::Tokens(SemanticTokens { result_id, data }),
    }
}

/// The edits, at most one, that turn `before` into `after`. A position and a
/// count are in integers, five to a token, as the protocol counts them.
fn token_edits(before: &[SemanticToken], after: &[SemanticToken]) -> Vec<SemanticTokensEdit> {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let end = before[start..]
        .iter()
        .rev()
        .zip(after[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let deleted = before.len() - start - end;
    let inserted = &after[start..after.len() - end];
    if deleted == 0 && inserted.is_empty() {
        return Vec::new();
    }
    let ints = |tokens: usize| u32::try_from(tokens * 5).unwrap_or(u32::MAX);
    vec![SemanticTokensEdit {
        start: ints(start),
        delete_count: ints(deleted),
        data: Some(inserted.to_vec()),
    }]
}

/// `textDocument/semanticTokens/range`: the tokens on the lines `range`
/// covers, which a client asks for first to colour what is on screen.
///
/// The tokens are the full answer's, so the two cannot disagree. Tokens are
/// sorted by position, so the lines are one run of them. Only the run's first
/// token is written again, because its line and start are counted from the
/// top of the file in place of from the token before it.
fn semantic_tokens_range(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
    range: Range,
) -> SemanticTokensRangeResult {
    let all = tokens_of(documents, encoding, uri);
    let (mut line, mut start) = (0_u32, 0_u32);
    let mut data = Vec::new();
    for token in all {
        if token.delta_line == 0 {
            start += token.delta_start;
        } else {
            line += token.delta_line;
            start = token.delta_start;
        }
        if line > range.end.line {
            break;
        }
        if line < range.start.line {
            continue;
        }
        data.push(if data.is_empty() {
            SemanticToken {
                delta_line: line,
                delta_start: start,
                ..token
            }
        } else {
            token
        });
    }
    SemanticTokensRangeResult::Tokens(SemanticTokens {
        result_id: None,
        data,
    })
}

/// `textDocument/definition` — where the name under the cursor is declared.
///
/// `null` for a document this server has nothing open for, for a cursor on
/// nothing it can follow, and for a declaration whose file this process cannot
/// spell as a URI — the three are one answer on the wire, and LSP has no shape
/// for telling them apart.
///
/// `Scalar` and not `Array`: a name resolves to one declaration or to none
/// (`rule:classes/names-resolve-case-sensitively`), so a list would be a shape
/// promising alternatives that cannot exist. The lookup is
/// [`definition::at`], which the `.lspt` suite calls too.
fn definition(
    documents: &Documents,
    completion_files: &CompletionFiles,
    encoding: PositionEncoding,
    params: &GotoDefinitionParams,
) -> Option<GotoDefinitionResponse> {
    let position = params.text_document_position_params.position;
    let analysed = documents.analysed(&params.text_document_position_params.text_document.uri)?;
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    let declared = definition::at(&analysed, completion_files, offset, encoding)?;
    Some(GotoDefinitionResponse::Scalar(Location {
        uri: uri_of(&declared.path)?,
        range: declared.range,
    }))
}

/// `textDocument/references` — every use of the name under the cursor, anywhere
/// the index reaches.
///
/// `null` for a document this server has nothing open for and for a cursor on
/// no name it can follow, on [`definition`]'s terms. An **empty list** is a
/// different answer and a real one: a name the index holds that nothing uses is
/// exactly what unused-member dimming is about, so it must not read as "ask me
/// again somewhere else".
///
/// `context.include_declaration` is honoured out of
/// [`SymbolIndex::declaration`] rather than by widening the occurrence query:
/// the two sides of the index are separate, and a client that did not ask for
/// the declaration would otherwise be sent it.
fn references(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &ReferenceParams,
) -> Option<Vec<Location>> {
    let position = params.text_document_position.position;
    let analysed = documents.analysed(&params.text_document_position.text_document.uri)?;
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    uses_of(
        documents,
        index,
        &analysed,
        offset,
        params.context.include_declaration,
        encoding,
    )
}

/// [`references`]' answer, from an analysis and an offset already in hand.
///
/// Split out for the `.lspt` runner, which asks this of a case it has already
/// analysed ([`references_of_case`]). What the wire half adds is reading a
/// position out of the parameters and converting it, so the index query itself
/// stays written once.
fn uses_of(
    documents: &Documents,
    index: &SymbolIndex,
    analysed: &Analysed,
    offset: BytePos,
    include_declaration: bool,
    encoding: PositionEncoding,
) -> Option<Vec<Location>> {
    // A local's uses are its body's, and the index holds no local.
    if let Some(sites) = local_sites(analysed, None, offset) {
        let sites: Vec<&Site> = sites.iter().collect();
        return Some(locations(documents, &sites, encoding));
    }
    let symbol = symbol_at(analysed, offset)?;
    // A `use` line is listed among the uses, in its place in the file, though
    // the CodeLens does not count it ([`SymbolIndex::imports_of`]).
    let sites: Vec<&Site> = query::references(index, &symbol, include_declaration)
        .into_iter()
        .map(|reference| reference.site)
        .collect();
    Some(locations(documents, &sites, encoding))
}

/// `textDocument/documentHighlight` — every use of the name under the cursor in
/// the document it was written in.
///
/// **[`references`]' query, filtered to the open file**, and that is the whole
/// of why this waited for the index rather than shipping with the rest of the
/// cursor answers: it needs resolution applied to *every* occurrence rather
/// than to the one under the cursor (`rule:ide/the-request-set-is-closed`). A
/// walk of its own here is
/// what `rule:ide/five-features-are-one-reference-index` refuses.
///
/// Every hit is `Text`, never `Read` or `Write`. Which of those an access is is
/// a fact about the access, and the index records where a name was used rather
/// than what was done to it — a kind this server cannot compute is better left
/// as the one LSP defaults to than guessed at.
fn document_highlight(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &DocumentHighlightParams,
) -> Option<Vec<DocumentHighlight>> {
    let position = params.text_document_position_params.position;
    let uri = &params.text_document_position_params.text_document.uri;
    let analysed = documents.analysed(uri)?;
    // The entry document's own file, because the answer cannot leave it: no
    // second file is loaded here where [`locations`] has to load one per hit.
    let file = analysed.map.file(analysed.entry);
    let offset = offset_at(file, position, encoding);
    let here = path_of(uri)?;

    Some(
        uses_in(index, &analysed, &here, offset)?
            .iter()
            .map(|site| DocumentHighlight {
                range: range_of(file, site.start, site.end, encoding),
                kind: Some(DocumentHighlightKind::TEXT),
            })
            .collect(),
    )
}

/// The sites in `here` that are uses of the name at `offset`.
///
/// [`uses_of`]'s narrowing, written once for the wire half and the `.lspt`
/// runner ([`highlights_of_case`]) the way that function is written once for
/// [`references`] and [`references_of_case`]. Sites rather than an answer,
/// because the two halves spell one differently: the wire needs a range in the
/// open document and a case needs a place it can name a file in.
///
/// A doc comment tag that names it is among them ([`SymbolIndex::mentions_in`]).
/// The declaration of a member or a type is not. `occurrences_in`
/// is uses only, and an editor asking this is asking what else on screen is
/// this same name rather than where it came from — which is [`references`]'
/// question, and the one request whose parameters carry a flag for it. A
/// local's declaration is among them: it is in the same body and on screen
/// with its reads, and [`crate::locals`] answers every site of a local at once.
fn uses_in(
    index: &SymbolIndex,
    analysed: &Analysed,
    here: &Path,
    offset: BytePos,
) -> Option<Vec<Site>> {
    if let Some(sites) = local_sites(analysed, Some(here), offset) {
        return Some(sites);
    }
    let symbol = symbol_at(analysed, offset)?;
    let mut sites: Vec<Site> = index
        .occurrences_in(here)
        .iter()
        .filter(|occurrence| *occurrence.symbol == *symbol)
        .map(|occurrence| occurrence.site.clone())
        .chain(
            index
                .mentions_in(here)
                .iter()
                .filter(|mention| mention.symbol == symbol)
                .map(|mention| mention.site.clone()),
        )
        .collect();
    sites.sort();
    Some(sites)
}

/// Every site of the local at `offset` in the entry document, declaration
/// included, or `None` where the cursor is on no local ([`crate::locals::at`]).
///
/// Each site is in the entry document, spelled under `here` when the caller
/// has the index's key for it, and under the entry's own canonical key
/// otherwise.
fn local_sites(analysed: &Analysed, here: Option<&Path>, offset: BytePos) -> Option<Vec<Site>> {
    let local = crate::locals::at(analysed, offset)?;
    let path = match here {
        Some(here) => here.to_path_buf(),
        None => crate::document::key_of(analysed.map.file(analysed.entry).path()?),
    };
    Some(
        local
            .sites
            .iter()
            .map(|span| Site {
                path: path.as_path().into(),
                start: span.start,
                end: span.end,
            })
            .collect(),
    )
}

/// Every site as a [`Location`], each file's positions counted in its own text.
///
/// One [`SourceMap`] for the whole answer with the open buffers overlaid on it,
/// and each file loaded once however many sites are in it: a site is a path and
/// two byte offsets rather than a span, so turning one into a range means
/// having read the file it is in, and a reference list is usually several sites
/// per file.
///
/// A file this process cannot load, or cannot spell as a URI, drops its own
/// sites and nothing else. The rest of the list is still every reference the
/// developer asked about, which beats refusing the answer over one file that
/// has been deleted since it was indexed.
fn locations(documents: &Documents, sites: &[&Site], encoding: PositionEncoding) -> Vec<Location> {
    let (map, loaded) = overlaid(documents, sites.iter().map(|site| &*site.path));

    sites
        .iter()
        .filter_map(|site| site_location(&map, &loaded, site, encoding))
        .collect()
}

/// One site as a [`Location`], from files [`overlaid`] already loaded.
///
/// `None` for a file that would not load or cannot be spelled as a URI, on
/// [`locations`]' terms.
fn site_location(
    map: &SourceMap,
    loaded: &HashMap<PathBuf, Option<SourceId>>,
    site: &Site,
    encoding: PositionEncoding,
) -> Option<Location> {
    let id = (*loaded.get(&*site.path)?)?;
    Some(Location {
        uri: uri_of(&site.path)?,
        range: range_of(map.file(id), site.start, site.end, encoding),
    })
}

/// `workspace/symbol` — the best [`crate::index::MATCHES`] declarations
/// [`SymbolIndex::matching`] finds for `query`, best match first.
///
/// Each range is the one the index keeps for the name, so no file is loaded.
/// The name is the member as its source writes it, a property's `$`
/// included, or the type's last segment. The container is the member's class,
/// or the type's namespace.
fn workspace_symbols(
    index: &SymbolIndex,
    encoding: PositionEncoding,
    query: &str,
) -> Vec<WorkspaceSymbol> {
    index
        .matching(query, crate::index::MATCHES)
        .iter()
        .filter_map(|found| {
            let declared = found.declared;
            let (container, name) = match declared.symbol.rsplit_once("::") {
                Some((class, member)) => (Some(class), member),
                None => match declared.symbol.rsplit_once('\\') {
                    Some((namespace, name)) => (Some(namespace), name),
                    None => (None, &*declared.symbol),
                },
            };
            Some(WorkspaceSymbol {
                name: name.to_owned(),
                kind: symbol_kind(declared.kind),
                tags: None,
                container_name: container.map(str::to_owned),
                location: OneOf::Left(Location {
                    uri: uri_of(&declared.site.path)?,
                    range: Range {
                        start: found.place[0].position(encoding),
                        end: found.place[1].position(encoding),
                    },
                }),
                data: None,
            })
        })
        .collect()
}

/// [`workspace_symbols`] for one `.lspt` case, over an index built for that
/// case alone and for [`lenses_of_case`]'s reason.
pub(crate) fn workspace_symbols_of_case(
    documents: &Documents,
    root: &Path,
    query: &str,
    encoding: PositionEncoding,
) -> Vec<WorkspaceSymbol> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    workspace_symbols(&index, encoding, query)
}

/// One source map with the open buffers overlaid, holding each of `paths`
/// loaded exactly once.
///
/// A file this process cannot load is `None` rather than an error, so what was
/// written in it drops out of the answer and the rest of it stands — which
/// beats refusing a whole reference list or hierarchy over one file that has
/// been deleted since it was indexed.
fn overlaid<'a>(
    documents: &Documents,
    paths: impl Iterator<Item = &'a Path>,
) -> (SourceMap, HashMap<PathBuf, Option<SourceId>>) {
    let mut map = SourceMap::new();
    documents.overlay(&mut map);
    let mut loaded: HashMap<PathBuf, Option<SourceId>> = HashMap::new();
    for path in paths {
        if !loaded.contains_key(path) {
            loaded.insert(path.to_path_buf(), map.load(path).ok());
        }
    }
    (map, loaded)
}

/// `textDocument/prepareRename` — the range of the name under the cursor that a
/// rename would change, or the message that says why it cannot be renamed.
///
/// `null` for a document this server has nothing open for, on [`definition`]'s
/// terms. [`rename::prepare`] decides, and the `.lspt` runner asks it too
/// ([`prepare_rename_of_case`]).
fn prepare_rename(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &TextDocumentPositionParams,
) -> Result<Option<PrepareRenameResponse>, String> {
    let Some(analysed) = documents.analysed(&params.text_document.uri) else {
        return Ok(None);
    };
    let file = analysed.map.file(analysed.entry);
    let offset = offset_at(file, params.position, encoding);
    let site = rename::prepare(index, &analysed, offset)?;
    Ok(Some(PrepareRenameResponse::Range(range_of(
        file, site.start, site.end, encoding,
    ))))
}

/// `textDocument/rename` — every edit that renames the name under the cursor,
/// in every file the index reaches, or the message that says why it cannot be
/// renamed.
///
/// `null` for a document this server has nothing open for. The edit is
/// `changes`, keyed by each file's URI: every edit replaces a name, so the
/// document versions `documentChanges` would carry add nothing a client
/// needs. A rename that moves a type's file is the one exception, because only
/// `documentChanges` can carry a `RenameFile`. Its text edits come first, at
/// the paths they have now, and the move last. A client that cannot move a
/// file is refused that rename, since the `autoload` that finds the type by
/// its file name would stop finding it.
fn rename_symbol(
    documents: &Documents,
    index: &SymbolIndex,
    settings: &Settings,
    encoding: PositionEncoding,
    params: &RenameParams,
) -> Result<Option<WorkspaceEdit>, String> {
    let position = &params.text_document_position;
    let Some(analysed) = documents.analysed(&position.text_document.uri) else {
        return Ok(None);
    };
    let offset = offset_at(
        analysed.map.file(analysed.entry),
        position.position,
        encoding,
    );
    let renamed = rename::rename(documents, index, &analysed, offset, &params.new_name)?;
    let moved = renamed
        .file
        .iter()
        .flat_map(|(from, to)| [from.as_path(), to.as_path()]);
    let rewritten = renamed.rewrites.iter().map(|rewrite| &*rewrite.site.path);
    if let Some(refusal) = fetched_refusal(rewritten.chain(moved)) {
        return Err(refusal);
    }
    let edits = located(documents, &renamed.rewrites, encoding);
    let Some((from, to)) = &renamed.file else {
        return Ok(Some(workspace_edit(edits)));
    };
    if !settings.client.rename_files {
        return Err(format!(
            "The type is in `{}`, and the file must have the same name as the type. This editor \
             cannot rename a file, so the type cannot be renamed here.",
            from.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    let (Some(old_uri), Some(new_uri)) = (uri_of(from), uri_of(to)) else {
        return Err(format!("`{}` cannot be renamed.", from.display()));
    };
    Ok(Some(moving_edit(edits, old_uri, new_uri)))
}

/// The refusal of an edit when one of `paths`, the files it would change,
/// move or create, belongs to a fetched package
/// ([`crate::refactor::fetched`]). `nvs code` gives the same refusal.
fn fetched_refusal<'a>(mut paths: impl Iterator<Item = &'a Path>) -> Option<String> {
    let path = paths.find(|path| crate::refactor::fetched(path))?;
    Some(crate::refactor::fetched_refusal(
        &path.display().to_string(),
    ))
}

/// The edits and then one file move, as `documentChanges`.
///
/// Each file's edits are one unversioned `TextDocumentEdit`, in path order,
/// because the edits replace names and do not depend on the version the client
/// has.
fn moving_edit(located: Vec<(Location, String)>, old_uri: Uri, new_uri: Uri) -> WorkspaceEdit {
    let mut by_file: BTreeMap<String, (Uri, Vec<OneOf<TextEdit, AnnotatedTextEdit>>)> =
        BTreeMap::new();
    for (at, new_text) in located {
        by_file
            .entry(at.uri.as_str().to_owned())
            .or_insert_with(|| (at.uri.clone(), Vec::new()))
            .1
            .push(OneOf::Left(TextEdit {
                range: at.range,
                new_text,
            }));
    }
    let mut operations: Vec<DocumentChangeOperation> = by_file
        .into_values()
        .map(|(uri, edits)| {
            DocumentChangeOperation::Edit(TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
                edits,
            })
        })
        .collect();
    operations.push(DocumentChangeOperation::Op(ResourceOp::Rename(
        RenameFile {
            old_uri,
            new_uri,
            options: None,
            annotation_id: None,
        },
    )));
    WorkspaceEdit {
        document_changes: Some(DocumentChanges::Operations(operations)),
        ..WorkspaceEdit::default()
    }
}

/// `workspace/willRenameFiles` — every `require` literal, `@see` file target
/// and `@example` path that names a file the client is about to move, written
/// again to name it at its new place.
///
/// `null` when the move changes nothing, which is what a client expects
/// from a server with nothing to add. A URI that names no file is skipped.
fn will_rename_files(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &RenameFilesParams,
) -> Option<WorkspaceEdit> {
    let moves: Vec<(PathBuf, PathBuf)> = params
        .files
        .iter()
        .filter_map(|file| {
            let old = path_of(&file.old_uri.parse().ok()?)?;
            let new = path_of(&file.new_uri.parse().ok()?)?;
            Some((old, new))
        })
        .collect();
    let rewrites = dragged(documents, index, &moves);
    (!rewrites.is_empty()).then(|| workspace_edit(located(documents, &rewrites, encoding)))
}

/// `workspace/executeCommand` — the response, and the edit to send with
/// `workspace/applyEdit` when the command makes one.
///
/// [`crate::commands::execute`] computes the edit with the engine `nvs code`
/// calls. A refusal is answered as `RequestFailed` with the engine's sentence,
/// which the client shows. A client that cannot apply an edit the server sends
/// is refused before any work.
fn execute_command(
    documents: &Documents,
    index: &SymbolIndex,
    settings: &Settings,
    encoding: PositionEncoding,
    request: Request,
) -> (Response, Option<WorkspaceEdit>) {
    let Request { id, method, params } = request;
    let params = match serde_json::from_value::<ExecuteCommandParams>(params) {
        Ok(params) => params,
        Err(error) => return (unreadable(id, &method, &error), None),
    };
    if !settings.client.apply_edit {
        return (
            refused(
                id,
                "This editor cannot apply an edit the server sends, so the command cannot run here."
                    .to_owned(),
            ),
            None,
        );
    }
    match crate::commands::execute(documents, index, &params.command, &params.arguments) {
        Ok(executed) => {
            let created = executed.created.iter().map(|(path, _)| path.as_path());
            let rewritten = executed.rewrites.iter().map(|rewrite| &*rewrite.site.path);
            if let Some(refusal) = fetched_refusal(rewritten.chain(created)) {
                return (refused(id, refusal), None);
            }
            let edits = located(documents, &executed.rewrites, encoding);
            let edit = match executed.created {
                None => workspace_edit(edits),
                Some(_) if !settings.client.create_files => {
                    return (
                        refused(
                            id,
                            "This command creates a file, and this editor cannot create a file \
                             the server sends."
                                .to_owned(),
                        ),
                        None,
                    );
                }
                Some((path, text)) => {
                    let Some(uri) = uri_of(&path) else {
                        return (
                            refused(id, format!("`{}` cannot be created.", path.display())),
                            None,
                        );
                    };
                    creating_edit(edits, uri, text)
                }
            };
            (Response::new_ok(id, serde_json::Value::Null), Some(edit))
        }
        Err(message) => (refused(id, message), None),
    }
}

/// One new file with `text`, then the edits, as `documentChanges`: a
/// `CreateFile` that fails where a file already is, the new file's text as
/// one insertion, and each other file's edits as one unversioned
/// `TextDocumentEdit`.
fn creating_edit(located: Vec<(Location, String)>, uri: Uri, text: String) -> WorkspaceEdit {
    let mut operations = vec![
        DocumentChangeOperation::Op(ResourceOp::Create(CreateFile {
            uri: uri.clone(),
            options: Some(CreateFileOptions {
                overwrite: Some(false),
                ignore_if_exists: Some(false),
            }),
            annotation_id: None,
        })),
        DocumentChangeOperation::Edit(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
            edits: vec![OneOf::Left(TextEdit {
                range: Range::default(),
                new_text: text,
            })],
        }),
    ];
    let mut by_file: BTreeMap<String, (Uri, Vec<OneOf<TextEdit, AnnotatedTextEdit>>)> =
        BTreeMap::new();
    for (at, new_text) in located {
        by_file
            .entry(at.uri.as_str().to_owned())
            .or_insert_with(|| (at.uri.clone(), Vec::new()))
            .1
            .push(OneOf::Left(TextEdit {
                range: at.range,
                new_text,
            }));
    }
    operations.extend(by_file.into_values().map(|(uri, edits)| {
        DocumentChangeOperation::Edit(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
            edits,
        })
    }));
    WorkspaceEdit {
        document_changes: Some(DocumentChanges::Operations(operations)),
        ..WorkspaceEdit::default()
    }
}

/// The edits a drag of each `(old, new)` path makes: [`rename::relocated`]'s
/// plan, which renames each autoloaded type to the name its new path gives,
/// or only the `require` edits of [`rename::moved`] where that plan is
/// refused. A client cannot refuse a drag, so a refused plan leaves the
/// diagnostics to name what broke.
fn dragged(
    documents: &Documents,
    index: &SymbolIndex,
    moves: &[(PathBuf, PathBuf)],
) -> Vec<Rewrite> {
    rename::relocated(documents, index, moves)
        .unwrap_or_else(|_| rename::moved(documents, index, moves))
}

/// Every rewrite as a [`Location`] and its text, each file's positions counted
/// in its own text, on [`locations`]' terms.
fn located(
    documents: &Documents,
    rewrites: &[Rewrite],
    encoding: PositionEncoding,
) -> Vec<(Location, String)> {
    let (map, loaded) = overlaid(
        documents,
        rewrites.iter().map(|rewrite| &*rewrite.site.path),
    );
    rewrites
        .iter()
        .filter_map(|rewrite| {
            let site = &rewrite.site;
            let id = (*loaded.get(&*site.path)?)?;
            let at = Location {
                uri: uri_of(&site.path)?,
                range: range_of(map.file(id), site.start, site.end, encoding),
            };
            Some((at, rewrite.text.clone()))
        })
        .collect()
}

/// The edits as one `WorkspaceEdit`, grouped by file.
#[expect(
    clippy::mutable_key_type,
    reason = "`WorkspaceEdit::changes` is keyed by `Uri`, and no key here is changed once inserted"
)]
fn workspace_edit(located: Vec<(Location, String)>) -> WorkspaceEdit {
    let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
    for (at, new_text) in located {
        changes.entry(at.uri).or_default().push(TextEdit {
            range: at.range,
            new_text,
        });
    }
    WorkspaceEdit {
        changes: Some(changes),
        ..WorkspaceEdit::default()
    }
}

/// `textDocument/prepareTypeHierarchy` — the type under the cursor, as the item
/// the two requests below are then asked about.
///
/// A developer opens a hierarchy from the `class C` line, which is a
/// declaration rather than a resolved use. [`symbol_at`] answers both readings
/// of a cursor, so this request asks it once and the reachable case and the
/// interesting one are one call.
///
/// A class and an interface, and nothing else. They are what
/// [`nvs_hir::ClassGraph`] holds an entry for, and an enum has neither an
/// `extends` grammar nor an `implements` clause it is allowed to write
/// (`rule:enums/no-class-machinery`), so a hierarchy rooted at one could only
/// ever be the item itself.
fn prepare_type_hierarchy(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &TypeHierarchyPrepareParams,
) -> Option<Vec<TypeHierarchyItem>> {
    let uri = &params.text_document_position_params.text_document.uri;
    let analysed = documents.analysed(uri)?;
    let offset = offset_at(
        analysed.map.file(analysed.entry),
        params.text_document_position_params.position,
        encoding,
    );

    let symbol = symbol_at(&analysed, offset)?;
    let declared = index.declaration(&symbol)?;
    if !matches!(declared.kind, DeclKind::Class | DeclKind::Interface) {
        return None;
    }
    Some(hierarchy_items(documents, &[declared], encoding))
}

/// Every declaration as a hierarchy item, each file's positions counted in its
/// own text.
///
/// **The item's `name` is the index's own spelling of the symbol, and it is
/// also its identity.** LSP keeps a `data` field for a server that needs to
/// recognise its own item when the client sends it back, and this one does not:
/// a name here is already the fully-qualified string every query in
/// [`crate::index`] is keyed on, so carrying it twice would be two spellings of
/// one thing and a second one to keep in step.
///
/// `range` and `selection_range` are the same range, which is the declared
/// name's own bytes. The index keeps a name and not a declaration's extent
/// (`crate::index::Site`), and a range invented to enclose more than that would
/// be a guess the client then reveals.
fn hierarchy_items(
    documents: &Documents,
    found: &[&Declaration],
    encoding: PositionEncoding,
) -> Vec<TypeHierarchyItem> {
    let (map, loaded) = overlaid(documents, found.iter().map(|declared| &*declared.site.path));

    found
        .iter()
        .filter_map(|declared| {
            let id = (*loaded.get(&*declared.site.path)?)?;
            let range = range_of(
                map.file(id),
                declared.site.start,
                declared.site.end,
                encoding,
            );
            Some(TypeHierarchyItem {
                name: declared.symbol.to_string(),
                kind: symbol_kind(declared.kind),
                tags: None,
                detail: None,
                uri: uri_of(&declared.site.path)?,
                range,
                selection_range: range,
                data: None,
            })
        })
        .collect()
}

/// `textDocument/prepareCallHierarchy` — the method under the cursor, as the
/// item the two call requests below are then asked about.
///
/// The cursor is read as [`prepare_type_hierarchy`] reads it, so the method's
/// own name and a call to it both answer. Anything but a method answers
/// nothing: only a method calls and is called.
fn prepare_call_hierarchy(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &CallHierarchyPrepareParams,
) -> Option<Vec<CallHierarchyItem>> {
    let uri = &params.text_document_position_params.text_document.uri;
    let analysed = documents.analysed(uri)?;
    let offset = offset_at(
        analysed.map.file(analysed.entry),
        params.text_document_position_params.position,
        encoding,
    );

    let symbol = symbol_at(&analysed, offset)?;
    let declared = index.declaration(&symbol)?;
    if declared.kind != DeclKind::Method {
        return None;
    }
    let (map, loaded) = overlaid(documents, std::iter::once(&*declared.site.path));
    Some(vec![call_item(&map, &loaded, declared, encoding)?])
}

/// Each method at the other end of `found`'s calls as a call hierarchy item,
/// with the ranges of its call sites.
///
/// A method the index no longer declares, or whose file this process cannot
/// load, drops out of the answer. The item's `name` is its identity, as
/// [`hierarchy_items`] says for a type.
fn call_edges(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    found: &[calls::Calls<'_>],
) -> Vec<(CallHierarchyItem, Vec<Range>)> {
    let declared: Vec<Option<&Declaration>> = found
        .iter()
        .map(|edge| index.declaration(&edge.method))
        .collect();
    let (map, loaded) = overlaid(
        documents,
        found
            .iter()
            .flat_map(|edge| edge.sites.iter().map(|site| &*site.path))
            .chain(declared.iter().flatten().map(|at| &*at.site.path)),
    );

    found
        .iter()
        .zip(declared)
        .filter_map(|(edge, declared)| {
            let item = call_item(&map, &loaded, declared?, encoding)?;
            let ranges = edge
                .sites
                .iter()
                .filter_map(|site| {
                    let id = (*loaded.get(&*site.path)?)?;
                    Some(range_of(map.file(id), site.start, site.end, encoding))
                })
                .collect();
            Some((item, ranges))
        })
        .collect()
}

/// One method's declaration as a call hierarchy item, its positions counted in
/// its own file's text.
fn call_item(
    map: &SourceMap,
    loaded: &HashMap<PathBuf, Option<SourceId>>,
    declared: &Declaration,
    encoding: PositionEncoding,
) -> Option<CallHierarchyItem> {
    let id = (*loaded.get(&*declared.site.path)?)?;
    let range = range_of(
        map.file(id),
        declared.site.start,
        declared.site.end,
        encoding,
    );
    Some(CallHierarchyItem {
        name: declared.symbol.to_string(),
        kind: SymbolKind::METHOD,
        tags: None,
        detail: None,
        uri: uri_of(&declared.site.path)?,
        range,
        selection_range: range,
        data: None,
    })
}

/// What an editor shows a declaration of this kind as.
///
/// A type alias is `TypeParameter` because LSP has no kind for an alias and
/// that is the one whose icon says "a name standing for a type" rather than
/// "a thing with members". An attribute declaration is `Struct`, the kind for
/// a set of named fields with no methods.
const fn symbol_kind(kind: DeclKind) -> SymbolKind {
    match kind {
        DeclKind::Class => SymbolKind::CLASS,
        DeclKind::Interface => SymbolKind::INTERFACE,
        DeclKind::Enum => SymbolKind::ENUM,
        DeclKind::TypeAlias => SymbolKind::TYPE_PARAMETER,
        DeclKind::Attribute => SymbolKind::STRUCT,
        DeclKind::Extend => SymbolKind::CLASS,
        DeclKind::Method => SymbolKind::METHOD,
        DeclKind::Property => SymbolKind::PROPERTY,
        DeclKind::Const => SymbolKind::CONSTANT,
        DeclKind::EnumCase => SymbolKind::ENUM_MEMBER,
        DeclKind::Field => SymbolKind::FIELD,
    }
}

/// `textDocument/codeLens` — how many uses the index holds of each name this
/// document declares, and where a type or a method sits in its hierarchy.
///
/// The third reader `rule:ide/five-features-are-one-reference-index` names, and
/// the cheapest of them: [`SymbolIndex::declarations_in`] is one map lookup,
/// the count is [`SymbolIndex::occurrences`] and the hierarchy is the
/// [`SymbolIndex::subtypes`] edge `textDocument/typeHierarchy` reads, so no
/// front end runs here at all.
/// That matters more here than for a cursor answer — a client asks for the
/// lenses of every visible document and asks again after every edit, which is
/// the cost `nvs.codeLens.enable` exists to let a developer refuse, and
/// refusing it is `None` rather than an empty list.
///
/// **A click lists what the lens counts.** A lens with something to list
/// carries [`Client::SHOW_LOCATIONS`], with the document, the lens's position
/// and the places as its arguments: the uses for a reference count, the
/// subtypes for a subclass or implementation count, and the methods for an
/// override lens. The places are the ones counted, so a reference list opened
/// from a lens holds no `use` line. A client that did not name that command in
/// `capabilities.experimental.commands`, and a lens that counts nothing, get
/// the empty command, which renders the title and runs nothing. Another
/// editor would answer an id it does not know with an error on every click
/// (`rule:ide/one-server-two-thin-clients`).
///
/// The places cost one [`SourceMap`] per answer, with each file that holds one
/// read once, and are paid only for a client that runs the command.
///
/// **Every declaration the index holds gets one**, an enum case included: a
/// case's reads are recorded against the case, so the count above one is the
/// count of the sites that read it. A `#[Test]` method and the class that
/// declares it get one only where something refers to them: the test runner
/// finds both by the attribute, so "no references" there would be true of
/// every test. **A hierarchy lens is written only where
/// it has something to say**: a type something extends or implements, a method
/// that overrides one, a method something overrides. Its absence is the
/// answer everywhere else, and a "no subclasses" above every class would be a
/// second line of nothing on most declarations of a file. Each follows the
/// reference count over the same name, in [`hierarchy_lenses`]'s order.
///
/// **A method that a route or a test reaches says so**, last, in [`used_by`]'s
/// words. A click runs the tests it counts, with [`Client::RUN_TESTS`] for a
/// client that named it. A method nothing reaches gets no such lens, for the
/// hierarchy lens's reason, and neither does a `#[Test]` method: it reaches
/// only itself, and the test view's own run button runs it.
///
/// **A `Core\Db` call a recorded request reached says what it ran there**,
/// after the declarations' lenses ([`query_lenses`]), and a route handler, a
/// dump and a throw site say what the recorded requests did there, last
/// ([`recorded_lenses`]).
fn code_lens(
    documents: &Documents,
    index: &SymbolIndex,
    reports: &Reports,
    settings: &Settings,
    encoding: PositionEncoding,
    uri: &Uri,
) -> Option<Vec<CodeLens>> {
    if !settings.code_lens {
        return None;
    }
    let path = path_of(uri)?;
    // One file and no graph: a site is two byte offsets into the text of the
    // file it is in, and the open buffer is what the client counts its own
    // positions in. The buffer is taken as it is, so no path is resolved to
    // find it.
    let mut map = SourceMap::new();
    let id = match documents.get(uri) {
        Some(document) if document.text().len() <= nvs_diagnostics::MAX_SOURCE_LEN => {
            map.add(path.display().to_string(), document.text())
        }
        _ => map.load(&path).ok()?,
    };
    let file = map.file(id);

    // A report names a file by its canonical path, and a URI's path is not one.
    let key = crate::document::key_of(&path);
    let declarations = index.declarations_in(&key);
    // The classes that declare a `#[Test]` method: the runner finds them, so
    // nothing in the code refers to one.
    let test_classes: Vec<&str> = declarations
        .iter()
        .filter(|declared| declared.test)
        .filter_map(|declared| declared.symbol.rsplit_once("::").map(|(class, _)| class))
        .collect();
    let lenses: Vec<(Range, String, Vec<&Site>, Vec<String>)> = declarations
        .iter()
        .flat_map(|declared| {
            let range = range_of(file, declared.site.start, declared.site.end, encoding);
            let uses: Vec<&Site> = index
                .occurrences(&declared.symbol)
                .into_iter()
                .map(|occurrence| &occurrence.site)
                .collect();
            let run_by_runner = declared.test || test_classes.contains(&&*declared.symbol);
            let counted =
                (!run_by_runner || !uses.is_empty()).then(|| (reference_count(uses.len()), uses));
            // A test reaches only itself, and the test view runs it already.
            let extent = declared.extent.filter(|_| !declared.test);
            let reached = extent.map(|(start, end)| {
                let lines = range_of(file, start, end, encoding);
                let tests = reports
                    .tests_reaching(&key, lines.start.line + 1, lines.end.line + 1)
                    .map(|tests| {
                        tests
                            .into_iter()
                            .filter(|test| index.declaration(test).is_some_and(|it| it.test))
                            .collect()
                    });
                used_by(&reach(index, &declared.symbol), tests)
            });
            let programs = programs_lenses(index, settings.root.as_deref(), &key, declared);
            counted
                .into_iter()
                .chain(hierarchy_lenses(index, declared))
                .map(move |(title, sites)| (range, title, sites, Vec::new()))
                .chain(
                    reached
                        .flatten()
                        .map(|(title, tests)| (range, title, Vec::new(), tests)),
                )
                .chain(
                    programs
                        .into_iter()
                        .map(move |title| (range, title, Vec::new(), Vec::new())),
                )
        })
        .collect();

    // The files the places are in, loaded once for every lens of the answer.
    let places = settings.client.show_locations.then(|| {
        overlaid(
            documents,
            lenses
                .iter()
                .flat_map(|(_, _, sites, _)| sites.iter().map(|site| &*site.path)),
        )
    });
    let queries = query_lenses(index, settings, &path, file, encoding);
    let copies = copy_lenses(settings, &path, file, encoding);
    let recorded = recorded_lenses(index, settings, &path, file, encoding);
    Some(
        lenses
            .into_iter()
            .map(|(range, title, sites, tests)| {
                if settings.client.run_tests && !tests.is_empty() {
                    return CodeLens {
                        range,
                        command: Some(Command {
                            title,
                            command: Client::RUN_TESTS.to_owned(),
                            arguments: Some(vec![serde_json::json!(tests)]),
                        }),
                        data: None,
                    };
                }
                let listed = places.as_ref().and_then(|(map, loaded)| {
                    let found: Vec<Location> = sites
                        .iter()
                        .filter_map(|site| site_location(map, loaded, site, encoding))
                        .collect();
                    (!found.is_empty()).then(|| {
                        vec![
                            serde_json::json!(uri),
                            serde_json::json!(range.start),
                            serde_json::json!(found),
                        ]
                    })
                });
                CodeLens {
                    range,
                    command: Some(Command {
                        title,
                        command: if listed.is_some() {
                            Client::SHOW_LOCATIONS.to_owned()
                        } else {
                            String::new()
                        },
                        arguments: listed,
                    }),
                    data: None,
                }
            })
            .chain(queries)
            .chain(copies)
            .chain(recorded)
            .collect(),
    )
}

/// One lens on each line of `path` where the newest recorded request that ran this text of the
/// file copied a value the compiler could not change in place, titled with how many copies it
/// made and the help of the copy's reason
/// (`rule:types/a-replaced-value-is-changed-in-place`).
///
/// The lines are the debug index's ([`recorded::copies_in`]), matched on the BLAKE3 of `file`'s
/// text, so an edited buffer gets no lens until a request ran its text. The lens covers the line
/// from its first character that is not a space. A click opens the request in the viewer, as a
/// query lens's does.
fn copy_lenses(
    settings: &Settings,
    path: &Path,
    file: &nvs_diagnostics::SourceFile,
    encoding: PositionEncoding,
) -> Vec<CodeLens> {
    let Some(db) = settings.debug_index.as_deref().and_then(recorded::open) else {
        return Vec::new();
    };
    let text = file.text();
    let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
    let mut viewer = None;
    recorded::copies_in(&db, settings.root.as_deref(), path, &hash)
        .into_iter()
        .filter_map(|copied| {
            let range = line_range(file, copied.line, encoding)?;
            let title = recorded::copies_title(&copied);
            let command = open_request(
                settings,
                path,
                &mut viewer,
                title,
                &copied.trace,
                copied.span.as_deref(),
            );
            Some(CodeLens {
                range,
                command: Some(command),
                data: None,
            })
        })
        .collect()
}

/// The 1-based line `line` of `file`, from its first character that is not a
/// space to its last, or `None` for a line the file does not have.
fn line_range(
    file: &nvs_diagnostics::SourceFile,
    line: usize,
    encoding: PositionEncoding,
) -> Option<Range> {
    let text = file.text();
    let start = file.line_start(line.checked_sub(1)?)?;
    let end = match file.line_start(line) {
        Some(end) => end,
        None => nvs_diagnostics::BytePos::try_from(text.len()).ok()?,
    };
    let written = text.get(start as usize..end as usize)?;
    let lead = written.len() - written.trim_start().len();
    let start = start + nvs_diagnostics::BytePos::try_from(lead).ok()?;
    let end = start + nvs_diagnostics::BytePos::try_from(written.trim().len()).ok()?;
    Some(range_of(file, start, end, encoding))
}

/// The lenses of what the recorded requests did at a route handler, a dump and
/// a throw site of `path`
/// (`rule:ide/a-lens-shows-what-a-route-a-dump-and-a-throw-recorded`).
///
/// A route lens sits on the handler's name, one for each route it handles,
/// and is keyed on the route's method and pattern ([`recorded::route`]). A
/// click opens the request list filtered to the route. A dump lens and a throw
/// lens sit on the record's line ([`recorded::dumps_in`],
/// [`recorded::throws_in`]), and only while the file is not newer than the
/// record ([`saved_at`]). A click opens the dump on its request's Dumps tab, or
/// the exception group. No index, and an index that cannot answer, give none.
fn recorded_lenses(
    index: &SymbolIndex,
    settings: &Settings,
    path: &Path,
    file: &nvs_diagnostics::SourceFile,
    encoding: PositionEncoding,
) -> Vec<CodeLens> {
    let Some(db) = settings.debug_index.as_deref().and_then(recorded::open) else {
        return Vec::new();
    };
    let now = now_us();
    let mut viewer = None;
    let mut found = Vec::new();
    for declared in index.declarations_in(path) {
        for written in &declared.routes {
            let Some((method, pattern)) = written.split_once(' ') else {
                continue;
            };
            let Some(ran) = recorded::route(&db, method, pattern) else {
                continue;
            };
            let title = recorded::route_title(&ran, now);
            let page = recorded::route_page(method, pattern);
            found.push(CodeLens {
                range: range_of(file, declared.site.start, declared.site.end, encoding),
                command: Some(open_page(settings, path, &mut viewer, title, page)),
                data: None,
            });
        }
    }
    // A file whose text in the editor is not the text on disk is newer than
    // every record, so it has no dump or throw lens.
    let Some(saved) = saved_at(path, file.text()) else {
        return found;
    };
    let root = settings.root.as_deref();
    for dumped in recorded::dumps_in(&db, root, path, saved) {
        let Some(range) = line_range(file, dumped.line, encoding) else {
            continue;
        };
        let title = recorded::dump_title(&dumped);
        let page = recorded::dump_page(&dumped);
        found.push(CodeLens {
            range,
            command: Some(open_page(settings, path, &mut viewer, title, page)),
            data: None,
        });
    }
    for thrown in recorded::throws_in(&db, root, path, saved) {
        let Some(range) = line_range(file, thrown.line, encoding) else {
            continue;
        };
        let title = recorded::throw_title(&thrown, now);
        let page = recorded::throw_page(&thrown);
        found.push(CodeLens {
            range,
            command: Some(open_page(settings, path, &mut viewer, title, page)),
            data: None,
        });
    }
    found
}

/// When `path` was last written, in microseconds since the epoch, while
/// `text`, the text the editor holds, is the file's text on disk. `None` when
/// it is not, and when the file cannot be read.
///
/// Spends one read of the file per lens answer, only when a debug index is
/// there.
fn saved_at(path: &Path, text: &str) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    let disk = std::fs::read(path).ok()?;
    (disk == text.as_bytes()).then(|| i64::try_from(since.as_micros()).unwrap_or(i64::MAX))
}

/// Now, in microseconds since the epoch.
fn now_us() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_micros()).unwrap_or(i64::MAX)
        })
}

/// `textDocument/codeLens`: [`code_lens`]'s answer, with its rows held in
/// place while the document's text does not parse ([`LensRows`]).
///
/// Answered outside [`answer`] because it is the one read that keeps something
/// for the next answer: the held rows, and the hash of what was sent, which a
/// settle compares to decide whether to ask the client again ([`settled`]).
fn lenses(
    documents: &Documents,
    index: &SymbolIndex,
    reports: &Reports,
    lens_rows: &mut LensRows,
    settings: &Settings,
    encoding: PositionEncoding,
    request: Request,
) -> Response {
    let Request { id, method, params } = request;
    let params = match serde_json::from_value::<CodeLensParams>(params) {
        Ok(params) => params,
        Err(error) => return unreadable(id, &method, &error),
    };
    let uri = &params.text_document.uri;
    let answer = lens_answer(
        documents, index, reports, lens_rows, settings, encoding, uri,
    );
    if documents.get(uri).is_some() {
        lens_rows.sent_moved(uri, answer.as_deref());
    }
    Response::new_ok(id, answer)
}

/// The lenses to send for `uri`: [`code_lens`]'s answer, with its rows held in
/// place while the text does not parse. No lenses for a document frees the
/// rows kept for it, so turning lenses off frees them.
fn lens_answer(
    documents: &Documents,
    index: &SymbolIndex,
    reports: &Reports,
    lens_rows: &mut LensRows,
    settings: &Settings,
    encoding: PositionEncoding,
    uri: &Uri,
) -> Option<Vec<CodeLens>> {
    let Some(fresh) = code_lens(documents, index, reports, settings, encoding, uri) else {
        lens_rows.forget(uri);
        return None;
    };
    let Some(document) = documents.get(uri) else {
        return Some(fresh);
    };
    let parses = document.path().is_some_and(|path| index.parses(path));
    Some(lens_rows.steady(uri, document.text(), parses, fresh))
}

/// One lens above each `Core\Db` call in `path` that the newest recorded
/// request reached, titled with what it ran there
/// (`rule:ide/a-query-lens-shows-what-one-recorded-request-ran-at-a-site`).
///
/// The calls are the index's ([`SymbolIndex::queries_in`]) and the figures the
/// debug index's ([`recorded::at_site`]), matched on the line a call starts on
/// and the BLAKE3 of `file`'s text, so an edited buffer gets no lens until a
/// request ran its text. No call, no index and an index that cannot answer
/// each give no lens.
///
/// A click opens the request in the viewer, with [`Client::OPEN`] for a client
/// that named it, at the `[debug] listen` of the program's configuration tree
/// ([`viewer_of`]), which is read once per answer and only when a lens has a
/// request to open.
fn query_lenses(
    index: &SymbolIndex,
    settings: &Settings,
    path: &Path,
    file: &nvs_diagnostics::SourceFile,
    encoding: PositionEncoding,
) -> Vec<CodeLens> {
    let calls = index.queries_in(path);
    if calls.is_empty() {
        return Vec::new();
    }
    let Some(db) = settings.debug_index.as_deref().and_then(recorded::open) else {
        return Vec::new();
    };
    let hash = blake3::hash(file.text().as_bytes()).to_hex().to_string();
    let mut viewer = None;
    calls
        .iter()
        .filter_map(|&(start, end)| {
            // A site's line is one-based, as `nvs_ir::Program::query_site_table` writes it.
            let line = file.line_col(start).0 + 1;
            let ran = recorded::at_site(&db, settings.root.as_deref(), path, line, &hash)?;
            let title = recorded::title(&ran);
            let command = open_request(
                settings,
                path,
                &mut viewer,
                title,
                &ran.trace,
                ran.span.as_deref(),
            );
            Some(CodeLens {
                range: range_of(file, start, end, encoding),
                command: Some(command),
                data: None,
            })
        })
        .collect()
}

/// The command a recorded lens titled `title` runs to open the request `trace`
/// and `span` in the viewer.
///
/// A client that runs [`Client::OPEN_VIEWER`] gets it with the viewer's path,
/// and opens the page itself. A client that runs only [`Client::OPEN`] gets the
/// page's address at the `[debug] listen` of the program's tree ([`viewer_of`]),
/// read once per answer into `viewer`. Any other client gets a lens with no
/// command.
fn open_request(
    settings: &Settings,
    path: &Path,
    viewer: &mut Option<(String, bool)>,
    title: String,
    trace: &str,
    span: Option<&str>,
) -> Command {
    let page = match span {
        Some(span) => format!("/requests/{trace}/{span}"),
        None => format!("/requests/{trace}"),
    };
    open_page(settings, path, viewer, title, page)
}

/// The command a recorded lens titled `title` runs to open the viewer's path
/// `page`, such as `/requests/<trace>/<span>?tab=dumps`, in the way
/// [`open_request`] says.
fn open_page(
    settings: &Settings,
    path: &Path,
    viewer: &mut Option<(String, bool)>,
    title: String,
    page: String,
) -> Command {
    if settings.client.open_viewer {
        return Command {
            title,
            command: Client::OPEN_VIEWER.to_owned(),
            arguments: Some(vec![serde_json::json!(page)]),
        };
    }
    if settings.client.open {
        let (listen, tls) = viewer.get_or_insert_with(|| viewer_of(path));
        return Command {
            title,
            command: Client::OPEN.to_owned(),
            arguments: Some(vec![serde_json::json!(recorded::page_url(
                listen, *tls, &page
            ))]),
        };
    }
    Command {
        title,
        command: String::new(),
        arguments: None,
    }
}

/// The address `nvs debug` serves the viewer on for the program `path` is in,
/// and whether it serves it over TLS: the tree's `[debug] listen` and
/// `tls_cert_file`, or the default address. `nvs debug` reads the tree of its
/// working directory, so a service started elsewhere with another address
/// gets a link to the wrong page.
fn viewer_of(path: &Path) -> (String, bool) {
    let data = nvs_config::data::config_file();
    let written = match crate::document::program_tree(path, data.as_deref()) {
        crate::document::Tree::Read { snapshot, .. } => snapshot
            .config
            .debug
            .as_ref()
            .map(|debug| (debug.listen.clone(), debug.tls_cert_file.is_some())),
        _ => None,
    };
    let (listen, tls) = written.unwrap_or((None, false));
    (
        listen.unwrap_or_else(|| nvs_config::defaults::DEBUG_LISTEN.to_owned()),
        tls,
    )
}

/// The "used by" lens of a method `reached` describes, as its title and the
/// tests a click runs, or nothing when no route and no test reaches it.
///
/// `reported` is the tests a coverage report saw reach the method, and `None`
/// where no report reached its file. Those are counted exactly. Otherwise the
/// tests are the call graph's, and the count says "static". A count off the
/// graph says "at least" where a call the graph does not follow may reach the
/// method ([`Reach::at_least`]).
fn used_by(reached: &Reach, reported: Option<Vec<String>>) -> Option<(String, Vec<String>)> {
    let counted = |count: usize, one: &str, many: &str, at_least: bool| {
        let prefix = if at_least { "at least " } else { "" };
        match count {
            1 => format!("{prefix}1 {one}"),
            _ => format!("{prefix}{count} {many}"),
        }
    };
    let (tests, exact) = match reported {
        Some(tests) => (tests, true),
        None => (reached.tests.clone(), false),
    };
    if reached.routes.is_empty() && tests.is_empty() {
        return None;
    }
    let routes = counted(reached.routes.len(), "route", "routes", reached.at_least);
    let counted_tests = counted(tests.len(), "test", "tests", reached.at_least && !exact);
    let title = if exact {
        format!("used by {routes}, {counted_tests}")
    } else {
        format!("used by {routes}, {counted_tests} (static)")
    };
    Some((title, tests))
}

/// The lenses that say which programs serve, have or run the method
/// `declared`, one per `#[Route]`, `#[Command]` and `#[Test]` it carries, in
/// that order. `key` is its file under `canonical_key`.
///
/// Each program of the workspace whose analysis read the file either serves
/// the method or has only the file's code, read off the features the file has
/// in that program ([`SymbolIndex::programs_reaching`]). A title lists them in
/// that order, joined by ` · `: "served by `Shop/public/index.nvs` · code
/// only in `Blog/public/index.nvs`". Where no program serves it, the title
/// starts by saying so. A path is shown relative to `root`, the workspace. A
/// program whose folder has only `links` reads no file of it, so it is not
/// among the readers and is not listed.
///
/// A method no program reaches gets no lens, and neither does a method in a
/// program's own entry that no other program reaches: the file is the
/// program, which the reader can see.
///
/// **Cost:** one pass over the index's reads per declaration with such an
/// attribute, and nothing for any other declaration.
fn programs_lenses(
    index: &SymbolIndex,
    root: Option<&Path>,
    key: &Path,
    declared: &Declaration,
) -> Vec<String> {
    use nvs_hir::autoload::Feature;
    if declared.serves.is_empty() {
        return Vec::new();
    }
    let programs = index.programs_reaching(key);
    if programs.is_empty() || programs.iter().all(|(entry, _)| entry == key) {
        return Vec::new();
    }
    let root = root.map(nvs_diagnostics::canonical_key);
    let shown = |entry: &Path| {
        let plain = nvs_diagnostics::plain_path(entry).into_owned();
        let relative = root
            .as_deref()
            .map(|root| nvs_diagnostics::plain_path(root).into_owned())
            .and_then(|root| plain.strip_prefix(&root).ok().map(Path::to_path_buf))
            .unwrap_or_else(|| plain.clone());
        let parts: Vec<String> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        format!("`{}`", parts.join("/"))
    };
    let listed = |entries: &[&PathBuf]| {
        entries
            .iter()
            .map(|entry| shown(entry))
            .collect::<Vec<_>>()
            .join(", ")
    };
    declared
        .serves
        .iter()
        .filter_map(|feature| {
            let (served_by, nobody) = match feature {
                Feature::Routes => ("served by", "no program serves this route"),
                Feature::Commands => ("a command of", "no program has this command"),
                Feature::Tests => ("run by", "no program runs this test"),
                _ => return None,
            };
            let with = |test: &dyn Fn(nvs_hir::autoload::Features) -> bool| -> Vec<&PathBuf> {
                programs
                    .iter()
                    .filter(|(_, features)| test(*features))
                    .map(|(entry, _)| entry)
                    .collect()
            };
            let serving = with(&|features| features.has(feature));
            let code_only = with(&|features| !features.has(feature) && features.has(Feature::Code));
            let mut parts = Vec::new();
            if serving.is_empty() {
                parts.push(nobody.to_owned());
            } else {
                parts.push(format!("{served_by} {}", listed(&serving)));
            }
            if !code_only.is_empty() {
                parts.push(format!("code only in {}", listed(&code_only)));
            }
            Some(parts.join(" · "))
        })
        .collect()
}

/// The hierarchy lenses above `declared`, as their titles and the places each
/// counts: what extends or implements a type, then what a method overrides and
/// how many override it.
///
/// A class's subtypes are subclasses, and an interface's are its
/// implementations, an interface that extends it among them, because that is
/// the word a developer reading the interface reaches for. A method names what
/// it overrides, since that is one or two declarations; what overrides it is a
/// count, since that list grows with the workspace.
fn hierarchy_lenses<'index>(
    index: &'index SymbolIndex,
    declared: &Declaration,
) -> Vec<(String, Vec<&'index Site>)> {
    let counted = |count: usize, one: &str, many: &str| match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {many}"),
    };
    let sites = |found: &[&'index Declaration]| -> Vec<&'index Site> {
        found.iter().map(|declaration| &declaration.site).collect()
    };
    let mut lenses = Vec::new();
    match declared.kind {
        DeclKind::Class | DeclKind::Interface => {
            let below = index.subtypes(&declared.symbol);
            if !below.is_empty() {
                let title = if declared.kind == DeclKind::Class {
                    counted(below.len(), "subclass", "subclasses")
                } else {
                    counted(below.len(), "implementation", "implementations")
                };
                lenses.push((title, sites(&below)));
            }
        }
        DeclKind::Method => {
            let above = index.overridden(&declared.symbol);
            if !above.is_empty() {
                let names: Vec<&str> = above.iter().map(|over| &*over.symbol).collect();
                lenses.push((format!("overrides {}", names.join(", ")), sites(&above)));
            }
            let below = index.overriders(&declared.symbol);
            if !below.is_empty() {
                lenses.push((counted(below.len(), "override", "overrides"), sites(&below)));
            }
        }
        _ => {}
    }
    lenses
}

/// One project, analysed and indexed once for one question asked by name.
///
/// What `nvs code` reads, and [`crate::query`] is how it reads it. The index
/// is built here, beside the session's and a `.lspt` case's, because this is
/// the module that owns one: a caller outside the server holds this value and
/// never builds an index of its own
/// (`rule:ide/five-features-are-one-reference-index`). Nothing is open in the
/// store, so every file is read from disk.
///
/// Built by [`workspace`] and dropped with the answer. It holds one index
/// entry per `.nvs` file under the root for as long as the caller keeps it.
#[derive(Debug)]
pub struct Workspace {
    /// The directory every `.nvs` file under which was indexed.
    root: PathBuf,
    /// The store the index was built from, surveyed so an autoloaded file
    /// resolves through its program's map.
    documents: Documents,
    /// Whether [`Self::documents`] holds the survey. Only a workspace built by
    /// [`workspace_answering`] over an index with nothing to analyse lacks it.
    surveyed: bool,
    /// The index, at workspace scope over [`Self::root`].
    index: SymbolIndex,
    /// The index file and the reason, where this call's save of it failed.
    unsaved: Option<(PathBuf, String)>,
}

impl Workspace {
    /// The directory the workspace was built over.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The store an analysis of one of its files reads through.
    ///
    /// # Panics
    ///
    /// In a debug build, when the store has no survey yet: an analysis
    /// through it would resolve an autoloaded file with no `autoload` map.
    /// Call [`Self::survey`] first on a workspace from [`workspace_answering`].
    #[must_use]
    pub fn documents(&self) -> &Documents {
        debug_assert!(
            self.surveyed,
            "an analysis reads the survey, so `Workspace::survey` runs first"
        );
        &self.documents
    }

    /// Finds every program under the root that declares `autoload`, where
    /// [`workspace_answering`] skipped that search. It reads each `.nvs` file
    /// under the root once, and parses every file such a program reaches.
    pub fn survey(&mut self) {
        if !self.surveyed {
            self.documents
                .survey(CheckScope::Workspace, Some(&self.root));
            self.surveyed = true;
        }
    }

    /// The one index, built over every `.nvs` file under the root.
    #[must_use]
    pub const fn index(&self) -> &SymbolIndex {
        &self.index
    }

    /// The index file and the reason its save failed, where this call saved
    /// it and the save failed. The index in memory is whole either way.
    #[must_use]
    pub fn unsaved(&self) -> Option<(&Path, &str)> {
        self.unsaved
            .as_ref()
            .map(|(file, why)| (file.as_path(), why.as_str()))
    }
}

/// Analyses and indexes every `.nvs` file under `root`, as an editor does for
/// a workspace at `CheckScope::Workspace`, with no index file: [`workspace_from`]
/// with `None`.
#[must_use]
pub fn workspace(root: &Path) -> Workspace {
    workspace_from(root, None)
}

/// The workspace under `root`, with the index file at `file` loaded first and
/// saved after, where there is one.
///
/// The survey runs before any analysis, for the reason [`serve`]'s does: an
/// autoloaded file resolves its names through the map of the program that
/// autoloads it. The index file keeps the survey, and a load whose changed
/// files cannot move it reads no file for it. The index is
/// loaded as the editor loads it ([`SymbolIndex::load_from`]),
/// on one thread per core. A file whose size and modification time match the
/// stamp the index recorded is not read. Every other indexed file and every
/// configuration input is read and hashed, so an entry is kept only where its
/// file has the text it was built from. No file is parsed by the load. Each
/// changed file's owner is analysed on the workers, which parses it once,
/// and then the readers its moved rows reach. The workers are stopped before
/// this returns. A file with errors is indexed with what its analysis
/// recovered.
///
/// The index is saved to `file` only when it changed, and a failed save
/// changes nothing. Two writers each rename a whole file, and the last
/// rename wins. Without a file, or with one that does not load, every `.nvs`
/// file under the root is analysed.
#[must_use]
pub fn workspace_from(root: &Path, file: Option<&Path>) -> Workspace {
    indexed(root, file, true)
}

/// [`workspace_from`] for a question the index answers alone, such as an
/// outline or the uses of a name. The survey runs only when the loaded index
/// has an entry to analyse. So a warm call on an unchanged tree reads no
/// `.nvs` file and parses none: it costs one `metadata` call per file and
/// the index file. An analysis through the result calls
/// [`Workspace::survey`] first ([`Workspace::documents`]).
#[must_use]
pub fn workspace_answering(root: &Path, file: Option<&Path>) -> Workspace {
    indexed(root, file, false)
}

/// [`workspace_from`] and [`workspace_answering`]. The index is loaded
/// first, and the load reads no lender. Where the index file stored the
/// lenders and no changed file could move one, the store takes them and no
/// file is read for them ([`Documents::lend`]). Otherwise `eager` surveys,
/// and so does a call whose index has work.
///
/// The index file is written where the index changed, and where this call
/// surveyed a tree whose file stored no lenders, so the next call takes them.
/// A failed write is kept for [`Workspace::unsaved`].
fn indexed(root: &Path, file: Option<&Path>, eager: bool) -> Workspace {
    let mut documents = Documents::new();
    let mut index = match file {
        Some(file) => SymbolIndex::load_from(&documents, CheckScope::Workspace, Some(root), file),
        None => SymbolIndex::planned(&documents, CheckScope::Workspace, Some(root)),
    };
    let stored = index.take_lenders();
    let held = stored.is_some();
    let surveyed = if let Some(lenders) = stored {
        documents.lend(lenders, root);
        true
    } else if eager || !index.pending().is_empty() {
        documents.survey(CheckScope::Workspace, Some(root));
        true
    } else {
        false
    };
    index.use_workers(0);
    index.settle(&documents);
    index.stop_workers();
    let mut unsaved = None;
    if let Some(file) = file
        && (index.generation() != 0 || (surveyed && !held))
    {
        let lenders = surveyed.then(|| documents.lenders());
        let saved = file
            .parent()
            .map_or(Ok(()), nvs_config::data::create_private_root)
            .and_then(|()| index.save_with_lenders(file, root, lenders));
        if let Err(err) = saved {
            unsaved = Some((file.to_owned(), err.to_string()));
        }
    }
    Workspace {
        root: root.to_owned(),
        documents,
        surveyed,
        index,
        unsaved,
    }
}

/// Where the index file of one workspace lives ([`index_home_of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexHome {
    /// The file in the data folder's `cache/lsp-index/`, the usual place.
    Data(PathBuf),
    /// The file in the user's cache folder ([`nvs_config::data::user_cache`]),
    /// because the data folder's index directory, `unwritable`, cannot be
    /// written. `unwritable` is `None` where there is no data folder.
    Cache {
        /// The index file.
        file: PathBuf,
        /// The data folder's index directory.
        unwritable: Option<PathBuf>,
    },
    /// No folder can be written, so a call analyses the whole tree and saves
    /// nothing. Each is the index directory that was tried, where there is one.
    Nowhere {
        /// The data folder's index directory.
        data: Option<PathBuf>,
        /// The user's cache folder's index directory.
        cache: Option<PathBuf>,
    },
}

impl IndexHome {
    /// The index file, where there is one.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::Data(file) | Self::Cache { file, .. } => Some(file),
            Self::Nowhere { .. } => None,
        }
    }
}

/// Where the index file of the workspace `root` lives: the data folder's
/// `cache/lsp-index/` where that can be written, and otherwise the user's
/// cache folder's `lsp-index/`. Each is created privately where it is
/// missing.
///
/// A directory that holds the root's index file already counts as writable,
/// so a warm call costs one `metadata` call here. Otherwise one empty file is
/// created in it and deleted, because a directory that exists may still be
/// read-only.
#[must_use]
pub fn index_home_of(root: &Path) -> IndexHome {
    let data = nvs_config::data::current().map(|folder| folder.lsp_index());
    if let Some(dir) = &data
        && let Some(file) = writable_file(dir, root)
    {
        return IndexHome::Data(file);
    }
    let cache = nvs_config::data::user_cache().map(|folder| folder.join("lsp-index"));
    match cache.as_deref().and_then(|dir| writable_file(dir, root)) {
        Some(file) => IndexHome::Cache {
            file,
            unwritable: data,
        },
        None => IndexHome::Nowhere { data, cache },
    }
}

/// The index file of `root` in `dir`, where `dir` can be written.
fn writable_file(dir: &Path, root: &Path) -> Option<PathBuf> {
    let file = crate::disk_index::file_for(dir, root);
    if file.is_file() {
        return Some(file);
    }
    nvs_config::data::create_private_root(dir).ok()?;
    let probe = dir.join(format!(".probe.{}", std::process::id()));
    std::fs::File::create_new(&probe).ok()?;
    drop(std::fs::remove_file(&probe));
    Some(file)
}

/// The index file of the workspace `root`, the one the editor reads and
/// writes for that root ([`index_home_of`]). `None` where no folder can be
/// written.
#[must_use]
pub fn index_file_of(root: &Path) -> Option<PathBuf> {
    index_home_of(root).file().map(Path::to_path_buf)
}

/// The settings one `.lspt` case is answered under.
///
/// The roster's own defaults, with the root set to the directory the runner
/// materialised the case into: a case's `--FILE--` sections are the whole of
/// its world, so `Workspace` over that directory is what makes the index hold
/// exactly them and nothing of the host it ran on. The scope is written out
/// rather than left to the default because a case is answered at workspace
/// scope whatever a client's default is
/// (`rule:ide/check-scope-defaults-to-the-workspace`).
///
/// The client runs [`Client::SHOW_LOCATIONS`], as the VS Code client does, so
/// a lens case freezes the places a click lists. No other client field is set:
/// a completion case freezes the plain text a client that named nothing gets.
/// The reference index of one `.lspt` case, built the way
/// [`references_of_case`] builds its own.
pub(crate) fn index_of_case(documents: &Documents, root: &Path) -> SymbolIndex {
    let settings = case_settings(root);
    let mut index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    index.read_project(settings.root.as_deref());
    index
}

fn case_settings(root: &Path) -> Settings {
    Settings {
        scope: CheckScope::Workspace,
        root: Some(root.to_owned()),
        client: Client {
            show_locations: true,
            run_tests: true,
            ..Client::default()
        },
        coverage: Some(root.join(CASE_REPORTS)),
        debug_index: Some(root.join(CASE_INDEX)),
        ..Settings::default()
    }
}

/// The debug index of a `.lspt` case, which the runner builds from the SQL a
/// case writes as `--FILE debug/index.sql--` ([`lenses_of_case`]).
const CASE_INDEX: &str = "debug/index.sqlite";

/// The SQL text a `.lspt` case writes its debug index as. Each `{{hash}}` in
/// it is replaced with the BLAKE3 of the case's document as it was written to
/// disk, so a frozen case does not depend on the line endings of a checkout.
const CASE_INDEX_SQL: &str = "debug/index.sql";

/// The directory of a `.lspt` case a coverage report is written into, as
/// `--FILE coverage/<name>.json--`. A file name in it that is relative is
/// relative to the case.
const CASE_REPORTS: &str = "coverage";

/// [`code_lens`] for one `.lspt` case, over an index built for that case alone.
///
/// The index is built here and not in [`crate::suite`] because this module is
/// the one that owns one: a runner holding its own would be the second builder
/// of the thing `rule:ide/five-features-are-one-reference-index` keeps to one,
/// which is what `crates/nvs-lsp/tests/index.rs` counts. A case is one
/// document at one moment, so this index is built for the question and dropped
/// with the answer — the refresh a session needs has nothing to do here.
pub(crate) fn lenses_of_case(
    documents: &Documents,
    root: &Path,
    uri: &Uri,
    encoding: PositionEncoding,
) -> Option<Vec<CodeLens>> {
    let settings = case_settings(root);
    // A debug index is a binary file, so a case writes it as SQL, and it is
    // built here, once per answer, before the lenses read it.
    if let Ok(sql) = std::fs::read_to_string(root.join(CASE_INDEX_SQL)) {
        let document = path_of(uri).and_then(|path| std::fs::read(path).ok())?;
        let sql = sql.replace("{{hash}}", blake3::hash(&document).to_hex().as_str());
        let _ = std::fs::remove_file(root.join(CASE_INDEX));
        let built =
            rusqlite::Connection::open(root.join(CASE_INDEX)).and_then(|db| db.execute_batch(&sql));
        if built.is_err() {
            return None;
        }
    }
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    let mut reports = Reports::new(settings.coverage.clone(), settings.root.clone());
    reports.refresh();
    code_lens(documents, &index, &reports, &settings, encoding, uri)
}

/// [`dimming`] for one `.lspt` case, over an index built for that case alone
/// and for [`lenses_of_case`]'s reason, so a `diagnostics` case publishes what
/// [`publish`] would.
pub(crate) fn dimming_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    uri: &Uri,
    encoding: PositionEncoding,
) -> Vec<lsp_types::Diagnostic> {
    let Some(path) = path_of(uri) else {
        return Vec::new();
    };
    let settings = case_settings(root);
    let mut index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    index.read_project(settings.root.as_deref());
    dimming(&index.dimmed(&path), settings.scope, analysed, encoding)
}

/// [`completion`] for one `.lspt` case, over an index built for that case
/// alone and for [`lenses_of_case`]'s reason. No completion file is read for a
/// case: a case's folder holds none.
///
/// The items and not a [`CompletionResponse`], because the runner narrows them
/// by the two arguments a completion case may write before it renders any of
/// them ([`crate::suite`]), and a wire shape has no place in between.
pub(crate) fn items_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    offset: BytePos,
) -> Vec<CompletionItem> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    completion::at(
        analysed,
        documents,
        &index,
        &CompletionFiles::default(),
        offset,
        settings.client,
        PositionEncoding::Utf8,
    )
}

/// [`references`] for one `.lspt` case, over an index built for that case
/// alone and for [`lenses_of_case`]'s reason.
///
/// **The declaration is included**, because that is what "find all references"
/// in an editor sends and a `--REQUEST--` line carries no argument to say
/// otherwise (`rule:ide/a-request-line-is-closed`). It is also the reading
/// that makes a case say something: the answer to "where is this name" is the
/// same list whether the cursor sits on the declaration or on a use, and a
/// corpus that left the declaration out would freeze two different lists for
/// one question.
pub(crate) fn references_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    offset: BytePos,
    encoding: PositionEncoding,
) -> Option<Vec<Location>> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    uses_of(documents, &index, analysed, offset, true, encoding)
}

/// [`document_highlight`] for one `.lspt` case, over an index built for that
/// case alone and for [`lenses_of_case`]'s reason.
///
/// [`Location`]s rather than the [`DocumentHighlight`]s the wire carries, so
/// the runner turns a hit into a place exactly as it does for
/// [`references_of_case`] and a highlight case freezes the same spelling a
/// reference case does. Every one of them is in `entry` by construction, which
/// is what the case is pinning: the kind each hit carries is `Text` and the
/// same for all of them, so there is nothing else a rendering could say.
pub(crate) fn highlights_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    entry: &Path,
    offset: BytePos,
    encoding: PositionEncoding,
) -> Option<Vec<Location>> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    let sites = uses_in(&index, analysed, entry, offset)?;
    let sites: Vec<&Site> = sites.iter().collect();
    Some(locations(documents, &sites, encoding))
}

/// [`prepare_rename`] for one `.lspt` case, over an index built for that case
/// alone and for [`lenses_of_case`]'s reason.
pub(crate) fn prepare_rename_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    offset: BytePos,
    encoding: PositionEncoding,
) -> Result<Range, String> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    let site = rename::prepare(&index, analysed, offset)?;
    Ok(range_of(
        analysed.map.file(analysed.entry),
        site.start,
        site.end,
        encoding,
    ))
}

/// [`rename_symbol`] for one `.lspt` case, over an index built for that case
/// alone and for [`lenses_of_case`]'s reason. Each edit is a [`Location`] so
/// the runner spells its file as it spells a reference, and a moved file is
/// its two paths. A case is answered as a client that can move a file.
pub(crate) fn rename_of_case(
    documents: &Documents,
    analysed: &Analysed,
    root: &Path,
    offset: BytePos,
    new_name: &str,
    encoding: PositionEncoding,
) -> Result<CaseRename, String> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    let renamed = rename::rename(documents, &index, analysed, offset, new_name)?;
    Ok((
        located(documents, &renamed.rewrites, encoding),
        renamed.file,
    ))
}

/// What [`rename_of_case`] gives: each edit, and the file a type's rename
/// moves.
pub(crate) type CaseRename = (Vec<(Location, String)>, Option<(PathBuf, PathBuf)>);

/// [`will_rename_files`] for one `.lspt` case, over an index built for that
/// case alone and for [`lenses_of_case`]'s reason.
pub(crate) fn file_renames_of_case(
    documents: &Documents,
    root: &Path,
    moves: &[(PathBuf, PathBuf)],
    encoding: PositionEncoding,
) -> Vec<(Location, String)> {
    let settings = case_settings(root);
    let index = SymbolIndex::build(documents, settings.scope, settings.root.as_deref());
    let rewrites = dragged(documents, &index, moves);
    located(documents, &rewrites, encoding)
}

/// What a lens says above a declaration `count` things refer to.
///
/// Singular, plural, and a word rather than a `0`: the line is read above a
/// declaration in an editor, where what is around it is prose and not a table.
fn reference_count(count: usize) -> String {
    match count {
        0 => "no references".to_owned(),
        1 => "1 reference".to_owned(),
        _ => format!("{count} references"),
    }
}

/// `textDocument/completion` — what may be written at the cursor.
///
/// A plain `Array`, never a `CompletionList`: this server offers what it has
/// resolved and has nothing more to offer if the developer types another
/// letter, so `isIncomplete` would be a promise to recompute that is never
/// worth keeping. Nothing is filtered by the prefix already typed either — the
/// client does that, and it does it without a round trip. The lookup is
/// [`completion::at`], which the `.lspt` suite calls too.
///
/// A request a trigger character raised is answered only where that character
/// finished a spelling ([`completion::continues_a_trigger`]): the editor asks
/// on the keystroke, and a `:` or a `>` is far more often an operator than the
/// end of `::` or `->`.
fn completion(
    documents: &Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    settings: &Settings,
    encoding: PositionEncoding,
    params: &CompletionParams,
) -> CompletionResponse {
    let position = params.text_document_position.position;
    let Some(analysed) = documents.analysed(&params.text_document_position.text_document.uri)
    else {
        return CompletionResponse::Array(Vec::new());
    };
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    let triggered = params
        .context
        .as_ref()
        .is_some_and(|context| context.trigger_kind == CompletionTriggerKind::TRIGGER_CHARACTER);
    if triggered && !completion::continues_a_trigger(&analysed, completion_files, offset) {
        return CompletionResponse::Array(Vec::new());
    }
    CompletionResponse::Array(card::keyed_to(
        completion::at(
            &analysed,
            documents,
            index,
            completion_files,
            offset,
            settings.client,
            encoding,
        ),
        &params.text_document_position.text_document.uri,
    ))
}

/// `textDocument/hover` — what the name under the cursor documents.
///
/// `null` for a document this server has nothing open for and for a cursor on
/// nothing it can say anything about, which are one answer on the wire for
/// [`definition`]'s reason. The lookup is [`hover::at`], which the `.lspt`
/// suite calls too, so what an editor shows and what a case freezes cannot
/// drift apart.
fn hover(
    documents: &Documents,
    completion_files: &CompletionFiles,
    encoding: PositionEncoding,
    params: &HoverParams,
) -> Option<lsp_types::Hover> {
    let position = params.text_document_position_params.position;
    let analysed = documents.analysed(&params.text_document_position_params.text_document.uri)?;
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    hover::at(&analysed, completion_files, offset, encoding)
}

/// `textDocument/signatureHelp` — the row of the call the cursor is inside.
///
/// `null` for a document this server has nothing open for and for a cursor
/// inside no call the checker resolved, which are one answer on the wire for
/// [`definition`]'s reason. The lookup is [`hover::help_at`], which is where
/// the row's one spelling lives.
fn signature_help(
    documents: &Documents,
    encoding: PositionEncoding,
    params: &SignatureHelpParams,
) -> Option<SignatureHelp> {
    let position = params.text_document_position_params.position;
    let analysed = documents.analysed(&params.text_document_position_params.text_document.uri)?;
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    hover::help_at(&analysed, offset)
}

/// `textDocument/typeDefinition` — where the type of what the cursor is on was
/// declared.
///
/// [`definition`] pointed one step further: that one answers where the *name*
/// under the cursor was declared, and this one reads the type the checker
/// recorded for it and answers where **that** was. The walk is the same one, so
/// a type declared in a required file is found for [`definition`]'s reason
/// rather than a second one.
///
/// `null` on [`definition`]'s terms, and additionally for a type that is not a
/// declaration — the lookup is [`definition::type_at`], which owns that list.
fn type_definition(
    documents: &Documents,
    encoding: PositionEncoding,
    params: &GotoDefinitionParams,
) -> Option<GotoDefinitionResponse> {
    let position = params.text_document_position_params.position;
    let analysed = documents.analysed(&params.text_document_position_params.text_document.uri)?;
    let offset = offset_at(analysed.map.file(analysed.entry), position, encoding);
    let declared = definition::type_at(&analysed, offset, encoding)?;
    Some(GotoDefinitionResponse::Scalar(Location {
        uri: uri_of(&declared.path)?,
        range: declared.range,
    }))
}

/// `textDocument/implementation` — every type below the one under the cursor,
/// at any depth, or every method that overrides the one under it.
///
/// [`query::implementations`] is the answer, the function `nvs code impls`
/// calls, so the editor and the command list the same declarations. It reads
/// the index's `subtypes` and `overriders`, which makes this
/// `rule:ide/five-features-are-one-reference-index`'s type-hierarchy reader
/// asked from a second place rather than a sixth feature arriving: the
/// hierarchy shows those edges as a tree and this shows them as a jump list.
/// The cursor is read as [`prepare_type_hierarchy`] reads it, so standing on a
/// declaration's own name and standing on a use of it are one answer.
///
/// `null` for a document this server has nothing open for and for a cursor on
/// no name the index holds. An **empty list** is a different answer and a real
/// one, for [`references`]' reason: an interface nothing implements is a fact
/// rather than a question to ask again somewhere else.
fn implementation(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &GotoDefinitionParams,
) -> Option<GotoDefinitionResponse> {
    let uri = &params.text_document_position_params.text_document.uri;
    let analysed = documents.analysed(uri)?;
    let offset = offset_at(
        analysed.map.file(analysed.entry),
        params.text_document_position_params.position,
        encoding,
    );
    let symbol = symbol_at(&analysed, offset)?;
    let found = query::implementations(index, &symbol).below;
    let sites: Vec<&Site> = found.iter().map(|declared| &declared.site).collect();
    Some(GotoDefinitionResponse::Array(locations(
        documents, &sites, encoding,
    )))
}

/// `textDocument/selectionRange` — the expand-selection chain at each position.
///
/// **One chain per position, in the same order**, which is the protocol's own
/// requirement rather than a courtesy: the client pairs the two lists by index,
/// so a short list silently moves every answer after the gap onto the wrong
/// cursor. That is why the two ways of having nothing to say are different
/// here. A document this server has nothing open for answers `null` — the whole
/// question is unanswerable, and `null` is the shape LSP gives that. A position
/// inside no node answers the empty range there and no parent: expand selection
/// has nowhere to go from a caret between two statements, and saying so keeps
/// the pairing that dropping it would break.
///
/// The chain itself is [`selection::at`], which the `.lspt` suite calls too.
fn selection_range(
    documents: &Documents,
    encoding: PositionEncoding,
    params: &SelectionRangeParams,
) -> Option<Vec<SelectionRange>> {
    let analysed = documents.analysed(&params.text_document.uri)?;
    let file = analysed.map.file(analysed.entry);
    Some(
        params
            .positions
            .iter()
            .map(|position| {
                let offset = offset_at(file, *position, encoding);
                selection::at(&analysed, offset, encoding).unwrap_or(SelectionRange {
                    range: Range {
                        start: *position,
                        end: *position,
                    },
                    parent: None,
                })
            })
            .collect(),
    )
}

/// The hints inside the range the client asked about.
///
/// **The walk is bounded by the range, and the answer narrowed here.** An
/// editor asks this request again for every range it scrolls onto, so
/// [`hints::in_range`] walks the statements that reach the range alone. The
/// range is turned into bytes once, and the filter below keeps the exact
/// positions.
///
/// The bounds are inclusive at both ends. A hint sits *between* two characters
/// rather than on one, so a hint at the first position of the visible range is
/// one the reader can see, and so is a hint at its last.
///
/// With `nvs.inlayHints.parameterNames` off, every hint of kind `PARAMETER` is
/// dropped here and the type hints stay. [`hints::for_document`] does not read
/// the setting, so it stays the one source of a hint.
fn inlay_hints(
    documents: &Documents,
    settings: &Settings,
    encoding: PositionEncoding,
    params: &InlayHintParams,
) -> Vec<InlayHint> {
    let Some(analysed) = documents.analysed(&params.text_document.uri) else {
        return Vec::new();
    };
    let file = analysed.map.file(analysed.entry);
    let lo = offset_at(file, params.range.start, encoding);
    let hi = offset_at(file, params.range.end, encoding);
    hints::in_range(&analysed, encoding, lo, hi)
        .into_iter()
        .filter(|hint| settings.parameter_names || hint.kind != Some(InlayHintKind::PARAMETER))
        .filter(|hint| {
            at_or_after(hint.position, params.range.start)
                && at_or_after(params.range.end, hint.position)
        })
        .collect()
}

/// Whether `position` is at or after `limit`, in the order a document reads.
fn at_or_after(position: Position, limit: Position) -> bool {
    (position.line, position.character) >= (limit.line, limit.character)
}

/// `textDocument/documentLink` — every written path [`links::for_document`]
/// resolved, a file as its `file:` URI and a directory as one ending in `/`.
///
/// Empty for a document this server has nothing open for, on
/// [`document_symbol`]'s terms. A link whose target this process cannot spell
/// as a URI is dropped rather than sent with none: `target: None` means "ask me
/// again", and a second question would get the same answer.
///
/// No tooltip. LSP shows one in place of the target, and the target is the file
/// path, which is the more useful of the two things there is to say.
fn document_link(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
) -> Vec<DocumentLink> {
    let Some(analysed) = documents.analysed(uri) else {
        return Vec::new();
    };
    links::for_document(&analysed, encoding)
        .into_iter()
        .filter_map(|link| {
            let target = if link.directory {
                directory_uri_of(&link.target)?
            } else if let Some(line) = link.line {
                // `#L<n>` is the 1-based line a client opens a `file:` URI at.
                format!("{}#L{}", uri_of(&link.target)?.as_str(), line + 1)
                    .parse()
                    .ok()?
            } else {
                uri_of(&link.target)?
            };
            Some(DocumentLink {
                range: link.range,
                target: Some(target),
                tooltip: None,
                data: None,
            })
        })
        .collect()
}

/// `textDocument/codeAction` — the fixes offered over the range asked about.
///
/// Every fix is a `Suggestion` a diagnostic already carried, and the one
/// refactor is the html-template rewrite, both answered by [`actions::at`],
/// which the `.lspt` suite calls too — so a light bulb and a frozen case offer
/// the same edit
/// (`rule:ide/a-code-action-ships-only-a-fix-a-diagnostic-already-knows`). Each
/// action carries its own kind, since the refactor's is never the one asked
/// for.
///
/// The edits cross as a [`WorkspaceEdit`] naming this document alone: an
/// action edits one file, and the file is the one the client asked about. Its
/// first edit and then its `also` are one list, so the client applies a rewrite
/// and its `use` line together. `diagnostics` is left unset — the client is holding the
/// published diagnostic already, and re-deriving the wire value here would be a
/// second place the same range is computed.
///
/// An empty list rather than `null` for a document nothing is open for, on
/// [`document_symbol`]'s terms.
fn code_actions(
    documents: &Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    encoding: PositionEncoding,
    params: &CodeActionParams,
) -> Vec<CodeActionOrCommand> {
    let Some(analysed) = documents.analysed(&params.text_document.uri) else {
        return Vec::new();
    };
    let file = analysed.map.file(analysed.entry);
    let start = offset_at(file, params.range.start, encoding);
    let end = offset_at(file, params.range.end, encoding);
    let kind = actions::Kind::asked_for(params.context.only.as_deref());
    let commands = if kind == actions::Kind::QuickFix {
        crate::commands::at(&analysed, index, start)
    } else {
        Vec::new()
    };
    let mut offered: Vec<CodeActionOrCommand> = actions::at(
        &analysed,
        documents,
        Some(index),
        completion_files,
        start,
        end,
        kind,
        encoding,
    )
    .into_iter()
    .map(|action| {
        let edits = std::iter::once(TextEdit {
            range: action.range,
            new_text: action.replacement,
        })
        .chain(action.also.into_iter().map(|edit| TextEdit {
            range: edit.range,
            new_text: edit.replacement,
        }))
        .collect();
        CodeActionOrCommand::CodeAction(CodeAction {
            title: action.title,
            kind: Some(CodeActionKind::from(action.kind)),
            edit: Some(WorkspaceEdit {
                changes: Some(
                    [(params.text_document.uri.clone(), edits)]
                        .into_iter()
                        .collect(),
                ),
                ..WorkspaceEdit::default()
            }),
            ..CodeAction::default()
        })
    })
    .collect();
    // A command's action carries no edit: the client asks for the text, runs
    // the command, and the server sends the edit then.
    offered.extend(commands.into_iter().map(|offer| {
        CodeActionOrCommand::CodeAction(CodeAction {
            title: offer.title.clone(),
            kind: Some(CodeActionKind::from(offer.kind.to_owned())),
            command: Some(Command {
                title: offer.title,
                command: offer.command.to_owned(),
                arguments: Some(
                    offer
                        .arguments
                        .into_iter()
                        .map(serde_json::Value::String)
                        .collect(),
                ),
            }),
            ..CodeAction::default()
        })
    }));
    offered
}

/// `nvs/redactions` — which bytes of one open document the client conceals.
///
/// The one request of Novis's own, so nothing in `lsp_types` spells its params
/// or its answer: a [`TextDocumentIdentifier`] goes in, exactly as
/// `rule:ide/redaction-ranges-come-from-the-server` names it, and a JSON array
/// of `{range, kind}` comes back.
///
/// An empty array rather than `null` for a document this server has nothing
/// open for, and the distinction carries more here than anywhere else on
/// [`document_symbol`]'s terms: `rule:ide/redaction-ranges-come-from-the-server`
/// has the client hold its last answer when none arrives, so an answer of
/// "nothing to conceal" must be an answer.
///
/// The walk is [`redactions::for_document`], which the `.lspt` suite calls too,
/// so what an editor conceals and what a case freezes cannot drift apart.
fn redaction_ranges(
    documents: &Documents,
    encoding: PositionEncoding,
    uri: &Uri,
) -> Vec<serde_json::Value> {
    documents.analysed(uri).map_or_else(Vec::new, |analysed| {
        redactions::for_document(&analysed, encoding)
            .into_iter()
            .map(|item| serde_json::json!({ "range": item.range, "kind": item.kind }))
            .collect()
    })
}

/// `nvs/imports` — the type names one range of an open document writes, and
/// what each resolved to, for the paste that carries them along
/// (`rule:ide/a-pasted-type-carries-its-use-line`).
///
/// [`redaction_ranges`]'s shape: a document goes in, a JSON array comes back,
/// and an empty array is the answer for a document the server was never told
/// about as much as for a range that names no type.
fn imports_in(
    documents: &Documents,
    encoding: PositionEncoding,
    params: &imports::Params,
) -> Vec<serde_json::Value> {
    documents
        .analysed(&params.text_document.uri)
        .map_or_else(Vec::new, |analysed| {
            let file = analysed.map.file(analysed.entry);
            let start = offset_at(file, params.range.start, encoding);
            let end = offset_at(file, params.range.end, encoding);
            imports::in_range(&analysed, start, end)
                .iter()
                .map(imports::Import::to_value)
                .collect()
        })
}

/// `nvs/importEdits` — the `use` lines a paste of the names `nvs/imports`
/// answered needs at one position of an open document, as the edits that
/// insert them, and none where every name already resolves there.
fn import_edits(
    documents: &Documents,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: &imports::EditsParams,
) -> Vec<TextEdit> {
    documents
        .analysed(&params.text_document.uri)
        .map_or_else(Vec::new, |analysed| {
            let file = analysed.map.file(analysed.entry);
            let offset = offset_at(file, params.position, encoding);
            imports::edits(&analysed, index, offset, &params.imports, encoding)
        })
}

/// `nvs/regions` — which spans of one open document are markup rather than
/// Novis.
///
/// [`redaction_ranges`]'s sibling: a document goes in, a JSON array comes back,
/// and an empty array is an answer rather than an omission — a client that
/// holds its last list keeps forwarding into a region the developer has since
/// deleted.
///
/// **Over a text, not over an analysis.** A boundary is a lexical fact and this
/// question arrives on the heels of an edit, so the text is lexed where every
/// other handler here resolves a graph and type-checks it; which text that is —
/// the params' own, or the buffer's when they carry none — is
/// [`regions::for_request`]'s, and the module doc beside it is where both
/// decisions are written down.
fn template_regions(
    documents: &Documents,
    encoding: PositionEncoding,
    params: &regions::Params,
) -> Vec<serde_json::Value> {
    regions::for_request(documents, encoding, params)
        .iter()
        .map(regions::wire)
        .collect()
}

/// What a document-sync notification changed, and so what has to be published
/// next.
struct Changed {
    /// The file whose text is different now, when the document names one.
    ///
    /// A path rather than the URI the notification carried, because an open
    /// document is republished when its own last analysis *read* this file, and
    /// a graph is walked by path.
    path: Option<PathBuf>,
    /// The document that is no longer open, when this was a `didClose`.
    closed: Option<Uri>,
    /// Whether this was an edit to an open buffer — a keystroke — rather than a
    /// document opening or closing.
    ///
    /// Only an edit is held back by `nvs.lsp.debounce`, and only an edit is
    /// replaced by the next one: two keystrokes in one buffer are one analysis,
    /// where a close arriving behind an edit is two things that both happened.
    edited: bool,
}

/// The id of the one request this server sends, the watcher's registration.
const WATCH_FILES: &str = "nvs/watch-files";

/// Whether the client can register a file watcher after the handshake.
fn can_watch(params: &InitializeParams) -> bool {
    params
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.did_change_watched_files)
        .and_then(|watched| watched.dynamic_registration)
        .unwrap_or(false)
}

/// The `client/registerCapability` request that asks the client to watch
/// [`completion_files::WATCHED`], every [`MANIFESTS`], every [`SOURCES`],
/// every [`SETTINGS`] and every [`EXTENSIONS`]. A glob alone, with no kind, is a watcher for a file created, changed or
/// deleted.
///
/// **The bound.** An included settings file whose name is not `nvs.toml` is
/// not watched here. Registering each index input as its own glob, again
/// whenever the inputs move, would close it.
fn watch_files() -> Request {
    let options = DidChangeWatchedFilesRegistrationOptions {
        watchers: [
            completion_files::WATCHED,
            MANIFESTS,
            SOURCES,
            SETTINGS,
            EXTENSIONS,
        ]
        .into_iter()
        .map(|glob| FileSystemWatcher {
            glob_pattern: GlobPattern::String(glob.to_owned()),
            kind: None,
        })
        .collect(),
    };
    let params = RegistrationParams {
        registrations: vec![Registration {
            id: WATCH_FILES.to_owned(),
            method: DidChangeWatchedFiles::METHOD.to_owned(),
            register_options: serde_json::to_value(options).ok(),
        }],
    };
    Request::new(
        RequestId::from(WATCH_FILES.to_owned()),
        RegisterCapability::METHOD.to_owned(),
        params,
    )
}

/// The id of the registration that watches the paths doc tags looked for,
/// before its number ([`DocWatch`]).
const WATCH_DOCS: &str = "nvs/watch-docs";

/// The paths doc tags looked for, as the server last told its own watcher and
/// the client to watch them.
///
/// A `@see` file target and an `@example` may name any file of the project,
/// and the five globs of [`watch_files`] watch only what the server reads as
/// source and settings. So the server registers one watcher per path an
/// indexed file's tag looked for ([`SymbolIndex::doc_paths`]), under a
/// registration of its own, whether a file is there or not. When the set
/// moves ([`SymbolIndex::doc_generation`]), it unregisters that registration
/// and registers the set as it is now. A client that cannot register gets the
/// paths counted by the server's own watcher ([`Watched::watch_inputs`]).
///
/// **Cost:** one compare per turn of the loop. Each time the set moves, one
/// unregister and one register request with one watcher per path, and nothing
/// else: a tag added or removed moves the set, and an edit that keeps the tags
/// does not.
#[derive(Debug)]
struct DocWatch {
    /// The index's [`SymbolIndex::doc_generation`] when the set was last sent.
    at: u64,
    /// Whether the client can register watched files.
    register: bool,
    /// Whether it takes a pattern relative to a folder, which names a path
    /// with no glob character to escape in its folders.
    relative: bool,
    /// The number of the registration in force, if one is.
    registered: Option<u64>,
    /// The number the next registration takes.
    next: u64,
}

impl DocWatch {
    /// What the client said it can watch. Nothing is sent until the index
    /// holds a path ([`follow`](Self::follow)).
    fn new(params: &InitializeParams) -> Self {
        let watched = params
            .capabilities
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.did_change_watched_files);
        Self {
            at: 0,
            register: can_watch(params),
            relative: watched
                .and_then(|watched| watched.relative_pattern_support)
                .unwrap_or(false),
            registered: None,
            next: 1,
        }
    }

    /// Tells the server's own watcher and the client the paths the index's
    /// doc tags look for now, when the set moved since it last did.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    fn follow(
        &mut self,
        connection: &Connection,
        index: &SymbolIndex,
        watched: Option<&Watched>,
    ) -> Result<(), ServerError> {
        if index.doc_generation() == self.at {
            return Ok(());
        }
        self.at = index.doc_generation();
        if let Some(watched) = watched {
            watched.watch_inputs(watched_paths(index));
        }
        if !self.register {
            return Ok(());
        }
        if let Some(number) = self.registered.take() {
            let params = lsp_types::UnregistrationParams {
                unregisterations: vec![lsp_types::Unregistration {
                    id: format!("{WATCH_DOCS}/{number}"),
                    method: DidChangeWatchedFiles::METHOD.to_owned(),
                }],
            };
            connection.sender.send(
                Request::new(
                    RequestId::from(format!("nvs/unwatch-docs/{number}")),
                    <lsp_types::request::UnregisterCapability as lsp_types::request::Request>::METHOD
                        .to_owned(),
                    params,
                )
                .into(),
            )?;
        }
        let watchers: Vec<FileSystemWatcher> = index
            .doc_paths()
            .filter_map(|path| doc_watcher(path, self.relative))
            .collect();
        if watchers.is_empty() {
            return Ok(());
        }
        let number = self.next;
        self.next += 1;
        let params = RegistrationParams {
            registrations: vec![Registration {
                id: format!("{WATCH_DOCS}/{number}"),
                method: DidChangeWatchedFiles::METHOD.to_owned(),
                register_options: serde_json::to_value(DidChangeWatchedFilesRegistrationOptions {
                    watchers,
                })
                .ok(),
            }],
        };
        connection.sender.send(
            Request::new(
                RequestId::from(format!("{WATCH_DOCS}/{number}")),
                RegisterCapability::METHOD.to_owned(),
                params,
            )
            .into(),
        )?;
        self.registered = Some(number);
        Ok(())
    }
}

/// A watcher for the one path `path`, a key of [`SymbolIndex::doc_paths`],
/// created, changed or deleted. With `relative`, the pattern is the path
/// below its nearest folder that exists, relative to that folder, so a folder
/// created later is watched too. Otherwise it is the whole path with `/`
/// between its parts. Each part is shown without the `\\?\` prefix, and a
/// glob character in it is escaped. `None` for a path that is not UTF-8.
fn doc_watcher(path: &Path, relative: bool) -> Option<FileSystemWatcher> {
    let plain = nvs_diagnostics::plain_path(path);
    let parts = |path: &Path| -> Option<String> {
        let parts: Option<Vec<String>> = path
            .components()
            .map(|part| part.as_os_str().to_str().map(glob_escaped))
            .collect();
        Some(parts?.join("/"))
    };
    let glob_pattern = if relative {
        let mut base = plain.parent()?;
        while !base.is_dir() {
            base = base.parent()?;
        }
        GlobPattern::Relative(lsp_types::RelativePattern {
            base_uri: OneOf::Right(uri_of(base)?),
            pattern: parts(plain.strip_prefix(base).ok()?)?,
        })
    } else {
        GlobPattern::String(glob_escaped(&plain.to_str()?.replace('\\', "/")))
    };
    Some(FileSystemWatcher {
        glob_pattern,
        kind: None,
    })
}

/// `text` with each glob character that would not match itself, `*`, `?`,
/// `[`, `{` and `}`, written as a class of that one character.
fn glob_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | '{' | '}') {
            out.push('[');
            out.push(c);
            out.push(']');
        } else {
            out.push(c);
        }
    }
    out
}

/// Every `package.toml`, whose `[[restrict]]` table an open document's check
/// reads.
const MANIFESTS: &str = "**/package.toml";

/// Every source file, which the index reads whether or not it is open.
const SOURCES: &str = "**/*.nvs";

/// Every `nvs.toml`, which an analysis's configuration tree reads. A change to
/// one raises the store's revision, so no kept analysis outlives the settings
/// it was typed against.
const SETTINGS: &str = "**/nvs.toml";

/// Every `.nvsx`, whose manifest an analysis's extension set reads. A change
/// to one the index read queues again every entry that reads it
/// ([`SymbolIndex::input_moved`]).
const EXTENSIONS: &str = "**/*.nvsx";

/// `named`, less each closed source whose text on disk is the text its index
/// record was built from. `built` gives that record's hash by canonical key,
/// or `None` where no record was built from the disk.
///
/// A watcher can report one write as two events, a truncate and a write, and
/// Windows often does. When both arrive after the write, the first turn
/// analyses the open readers again and rebuilds the file's record from the
/// text it read. The second event then finds that text and starts no turn, so
/// which of the two happened does not decide what the server keeps at rest
/// (`rule:programs/memory-comes-back-to-its-baseline`).
///
/// **The record decides, never a read of the event before.** A turn reads the
/// file after its event was judged, so a write that lands between the two is
/// what the turn analyses. A hash kept from the event's own read then named
/// the text before that write, and the next event of a write back to it
/// started no turn: the server kept the diagnostics of a text no longer on
/// disk. The record's hash is of the text the analysis loaded, so a write the
/// last turn did not see always starts a turn. A file with no record, or with
/// one an open buffer built, always does too.
///
/// **Every open reader's analysis decides too.** A worker can build the record
/// from a later read than the one an open reader's kept analysis loaded, so
/// the record names the text on disk while the reader's diagnostics are of
/// the text before. The caller's `built` gives a hash only where each open
/// reader's kept analysis loaded that same text
/// ([`Documents::readers_loaded`]).
///
/// **Cost:** one read and one hash of each closed source an event names. The
/// turn it starts reads that file anyway. Nothing is kept between events.
fn moved_sources(
    named: Vec<PathBuf>,
    built: impl Fn(&Path) -> Option<nvs_config::cache::Digest>,
) -> Vec<PathBuf> {
    named
        .into_iter()
        .filter(|path| {
            let Some(built) = built(&canonical_key(path)) else {
                return true;
            };
            std::fs::read(path)
                .ok()
                .is_none_or(|text| nvs_config::cache::content_hash(&text) != built)
        })
        .collect()
}

/// Whether a watcher event names at least one path, and every path it names is
/// a `.nvs` file that no document has open. An event with no path is a rescan
/// or a failed watch, which may have lost a change, so it names something else.
/// So does a payload that will not deserialize.
fn names_only_closed_sources(params: &serde_json::Value, documents: &Documents) -> bool {
    let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone()) else {
        return false;
    };
    if params.changes.is_empty() {
        return false;
    }
    let open: Vec<PathBuf> = documents
        .iter()
        .filter_map(|document| document.path().map(canonical_key))
        .collect();
    params.changes.iter().all(|change| {
        path_of(&change.uri).is_some_and(|path| {
            path.extension().is_some_and(|ext| ext == "nvs")
                && !open.contains(&canonical_key(&path))
        })
    })
}

/// The path of each `.nvs` file a watcher event names that no document has
/// open. An open file's buffer is what the index reads, so a change on disk
/// under it is not a change the index sees. A path with no extension that is
/// a folder, or is gone, is a folder that was created, renamed or deleted:
/// it names every file under it that the index holds or the tree's walk
/// finds ([`SymbolIndex::under`]). A payload that will not deserialize names
/// none.
fn changed_closed_sources(
    params: &serde_json::Value,
    documents: &Documents,
    index: &SymbolIndex,
    scope: CheckScope,
    root: Option<&Path>,
) -> Vec<PathBuf> {
    let open: Vec<PathBuf> = documents
        .iter()
        .filter_map(|document| document.path().map(canonical_key))
        .collect();
    serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone())
        .map(|params| {
            let named: Vec<PathBuf> = params
                .changes
                .iter()
                .filter_map(|change| path_of(&change.uri))
                .collect();
            let mut paths: Vec<PathBuf> = named
                .iter()
                .filter(|path| path.extension().is_some_and(|ext| ext == "nvs"))
                .filter(|path| !open.contains(&canonical_key(path)))
                .cloned()
                .collect();
            for folder in named
                .iter()
                .filter(|path| path.extension().is_none() && (path.is_dir() || !path.exists()))
            {
                paths.extend(index.under(documents, scope, root, folder));
            }
            paths.sort();
            paths.dedup();
            paths
        })
        .unwrap_or_default()
}

/// Whether a watcher event names a configuration input of `index`, which
/// then queues again every entry that reads it ([`SymbolIndex::input_moved`]).
/// Every path but a `.nvs` file is asked. A payload that will not deserialize
/// names none.
fn changed_inputs(params: &serde_json::Value, index: &mut SymbolIndex) -> bool {
    let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone()) else {
        return false;
    };
    let mut moved = false;
    for path in params
        .changes
        .iter()
        .filter_map(|change| path_of(&change.uri))
    {
        if path.extension().is_some_and(|ext| ext == "nvs") {
            continue;
        }
        moved |= index.input_moved(&path);
    }
    moved
}

/// What a watcher event moved among the paths doc tags looked for: it queues
/// again each indexed file whose tag named a path the event names
/// ([`SymbolIndex::doc_moved`]), and gives the open documents whose analysis
/// read one ([`Documents::reading`]), sorted and each once.
///
/// `None` when every path the event names is one no analysis read: no doc
/// tag looked for it, it matches none of the five globs, it has an extension,
/// so it is no folder, and it is no configuration input. Such an event moves
/// nothing, so the caller keeps every kept analysis. An event with no path is
/// a rescan, and a payload that will not deserialize names everything.
///
/// A `.nvs` file that exists is left to the path a closed source takes, which
/// publishes every open document that read it.
/// **Cost:** per path, two `canonicalize` calls, one read and hash of each
/// path under it that an indexed file read, and one pass over each open
/// document's graph.
fn changed_docs(
    params: &serde_json::Value,
    index: &mut SymbolIndex,
    documents: &Documents,
) -> Option<Vec<Uri>> {
    let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone()) else {
        return Some(Vec::new());
    };
    if params.changes.is_empty() {
        return Some(Vec::new());
    }
    let mut readers: Vec<Uri> = Vec::new();
    let mut read = false;
    for path in params
        .changes
        .iter()
        .filter_map(|change| path_of(&change.uri))
    {
        read |= index.doc_moved(&path);
        let source = path.extension().is_some_and(|ext| ext == "nvs");
        if !source || !path.exists() {
            let open = documents.reading(&canonical_key(&path));
            read |= !open.is_empty();
            readers.extend(open.into_iter().cloned());
        }
        read |= crate::watcher::globbed(&path)
            || path.extension().is_none()
            || index.names_input(&path);
    }
    readers.sort();
    readers.dedup();
    read.then_some(readers)
}

/// Every path the server's own watcher counts besides the five globs: the
/// index's configuration inputs and each path a doc tag looked for.
fn watched_paths(index: &SymbolIndex) -> impl Iterator<Item = &Path> {
    index.input_paths().chain(index.doc_paths())
}

/// The path of each `package.toml` a watcher event names. A payload that will
/// not deserialize names none.
fn changed_manifests(params: &serde_json::Value) -> Vec<PathBuf> {
    serde_json::from_value::<DidChangeWatchedFilesParams>(params.clone())
        .map(|params| {
            params
                .changes
                .iter()
                .filter_map(|change| path_of(&change.uri))
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name == nvs_config::grants::FILE)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Reads again each completion file a watcher event names, and publishes what
/// is wrong with them. The event's kind is not read, because
/// [`CompletionFiles::refresh`] looks at the file itself. A payload that will
/// not deserialize is dropped, as [`apply`] drops one.
///
/// # Errors
///
/// As [`publish`].
fn refresh_completion_files(
    connection: &Connection,
    files: &mut CompletionFiles,
    index: &SymbolIndex,
    encoding: PositionEncoding,
    params: serde_json::Value,
) -> Result<(), ServerError> {
    let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params) else {
        return Ok(());
    };
    let mut reloaded = false;
    for change in params.changes {
        let Some(path) = path_of(&change.uri) else {
            continue;
        };
        match files.refresh(&path) {
            Reload::Ignored | Reload::Unchanged => {}
            Reload::Read => reloaded = true,
            Reload::Dropped => {
                reloaded = true;
                send(connection, &change.uri, None, Vec::new())?;
            }
        }
    }
    if reloaded {
        files.check(index);
        publish_completion_files(connection, files, encoding)?;
    }
    Ok(())
}

/// Publishes what is wrong with every completion file outside `vendor/`, each
/// on its own URI, and an empty list for a file with nothing wrong.
///
/// # Errors
///
/// As [`publish`].
fn publish_completion_files(
    connection: &Connection,
    files: &CompletionFiles,
    encoding: PositionEncoding,
) -> Result<(), ServerError> {
    for (path, findings) in files.findings() {
        let (Some(uri), Some(text)) = (uri_of(path), files.text(path)) else {
            continue;
        };
        let mut map = SourceMap::new();
        let id = map.add(path.display().to_string(), text);
        let file = map.file(id);
        let diagnostics = findings
            .into_iter()
            .map(|finding| completion_file_diagnostic(finding, file, encoding))
            .collect();
        send(connection, &uri, None, diagnostics)?;
    }
    Ok(())
}

/// One completion-file finding as the wire carries it, positioned in `file`.
fn completion_file_diagnostic(
    finding: &Finding,
    file: &nvs_diagnostics::SourceFile,
    encoding: PositionEncoding,
) -> lsp_types::Diagnostic {
    let byte = |offset: usize| BytePos::try_from(offset).unwrap_or(BytePos::MAX);
    let (start, end) = finding.span;
    lsp_types::Diagnostic {
        range: range_of(file, byte(start), byte(end), encoding),
        severity: Some(if finding.kind.is_hint() {
            lsp_types::DiagnosticSeverity::HINT
        } else {
            lsp_types::DiagnosticSeverity::WARNING
        }),
        code: Some(lsp_types::NumberOrString::String(
            finding.kind.code().as_str().to_owned(),
        )),
        source: Some(SOURCE.to_owned()),
        message: finding.message.clone(),
        ..lsp_types::Diagnostic::default()
    }
}

/// Applies a document-sync notification to the store, and says what it changed.
///
/// `None` when nothing did: a notification this server does not act on is
/// dropped by definition — the protocol gives it no reply — and a payload that
/// will not deserialize is dropped on the same terms, since there is no error
/// response to send and the alternative to ignoring it is dying on a message
/// the client thinks it has already delivered. An edit to a document nobody
/// opened is the third case, and publishing for it would be publishing for a
/// file that is not open.
fn apply(
    documents: &mut Documents,
    encoding: PositionEncoding,
    notification: Notification,
) -> Option<Changed> {
    let Notification { method, params } = notification;

    match method.as_str() {
        DidOpenTextDocument::METHOD => {
            let params = serde_json::from_value::<DidOpenTextDocumentParams>(params).ok()?;
            let opened = params.text_document;
            let path = path_of(&opened.uri);
            documents.open(opened.uri, opened.version, opened.text);
            Some(Changed {
                path,
                closed: None,
                edited: false,
            })
        }
        DidChangeTextDocument::METHOD => {
            let params = serde_json::from_value::<DidChangeTextDocumentParams>(params).ok()?;
            let document = params.text_document;
            // `TextDocumentSyncKind::INCREMENTAL`, which `server_capabilities`
            // declares: each event replaces a range, applied in order, each
            // to the text the one before it left. An event with no range is
            // the whole document, which the protocol still allows.
            let mut edited = false;
            for change in params.content_changes {
                edited |= match change.range {
                    Some(range) => documents.change_range(
                        &document.uri,
                        document.version,
                        range,
                        &change.text,
                        encoding,
                    ),
                    None => documents.change(&document.uri, document.version, change.text),
                };
            }
            if edited {
                Some(Changed {
                    path: path_of(&document.uri),
                    closed: None,
                    edited: true,
                })
            } else {
                None
            }
        }
        DidCloseTextDocument::METHOD => {
            let params = serde_json::from_value::<DidCloseTextDocumentParams>(params).ok()?;
            let uri = params.text_document.uri;
            let path = path_of(&uri);
            if documents.close(&uri) {
                Some(Changed {
                    path,
                    closed: Some(uri),
                    edited: false,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Publishes for every open document `changed` made stale, and for nothing
/// else.
///
/// The list is [`Documents::to_republish`]'s: the edited document itself, and
/// every open document whose last analysis read the edited file. A document
/// nobody opened is not on it
/// (`rule:ide/an-open-document-is-its-own-entry-point`).
///
/// Each one is analysed as its own entry point and sent its own file's
/// diagnostics, **including when there are none** — a client keeps what it was
/// last sent until it is told otherwise, so the empty list is the only thing
/// that clears a squiggle the edit fixed.
///
/// The index joins that list at the end, which is unused-member dimming
/// (`rule:ide/five-features-are-one-reference-index`) and the one thing here a
/// compiler phase did not report. It is empty unless `scope` is
/// `CheckScope::Workspace`, so the default publishes exactly what it published
/// before the setting existed.
///
/// `refreshed` is what [`SymbolIndex::refresh`] has already analysed of the
/// open documents. A document on the list whose version one of those read is
/// published from it, and every other one is analysed here.
///
/// # Errors
///
/// Fails when the writer thread is gone, which is terminal for the same reason
/// a framing error is.
#[allow(clippy::too_many_arguments)]
fn publish(
    connection: &Connection,
    documents: &mut Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    scope: CheckScope,
    encoding: PositionEncoding,
    changed: &Changed,
    refreshed: Vec<(Uri, Analysed)>,
) -> Result<(), ServerError> {
    if let Some(closed) = &changed.closed {
        // A closed document is published for one last time, with nothing in
        // it. Not a contradiction of "for open documents only": this retracts
        // rather than reports, and leaving it out would leave a squiggle
        // outliving the buffer it was about.
        send(connection, closed, None, Vec::new())?;
    }

    let Some(path) = &changed.path else {
        return Ok(());
    };
    // Owned, because the walk below needs the store mutably to record each
    // graph. One URI per open document at most, and usually one.
    let stale: Vec<Uri> = documents.to_republish(path).into_iter().cloned().collect();
    publish_each(
        connection,
        documents,
        index,
        completion_files,
        (scope, encoding),
        stale,
        refreshed,
        Sends::All,
    )
}

/// Which of the documents [`publish_each`] analyses it sends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sends {
    /// Every one. The client waits for the publish of its own edit.
    All,
    /// Each one whose version or diagnostics are not the ones last sent
    /// ([`Documents::sent_moved`]).
    Moved,
}

/// [`publish`]'s sends, for each open document in `stale`: each is analysed,
/// or published from the analysis in `refreshed` that read its version, and
/// sent its own file's diagnostics, an empty list included. `sends` says
/// whether a document whose diagnostics did not change is sent.
///
/// # Errors
///
/// As [`publish`].
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's own state, handed over field by field as `publish` takes it"
)]
fn publish_each(
    connection: &Connection,
    documents: &mut Documents,
    index: &SymbolIndex,
    completion_files: &CompletionFiles,
    (scope, encoding): (CheckScope, PositionEncoding),
    stale: Vec<Uri>,
    mut refreshed: Vec<(Uri, Analysed)>,
    sends: Sends,
) -> Result<(), ServerError> {
    for uri in stale {
        let held = refreshed
            .iter()
            .position(|(of, held)| *of == uri && documents.is_current(&uri, held.version));
        let fresh = match held {
            Some(at) => Some(refreshed.swap_remove(at).1),
            None => analyse(documents, &uri),
        };
        let Some(analysed) = fresh else {
            continue;
        };
        // Rebuilt from the walk that has just run, which is what makes the
        // *next* edit to a file this document requires reach this document.
        documents.record_graph(&uri, analysed.files());
        // A stub is generated, read-only and never the reader's to fix: its
        // bodies are empty and do not type-check, so it is published with
        // nothing rather than with every refusal an empty body earns.
        let stub = path_of(&uri)
            .zip(documents.stubs())
            .is_some_and(|(path, stubs)| stubs.holds(&path));
        let mut diagnostics = if stub {
            Vec::new()
        } else {
            for_document(&analysed, completion_files, Phases::Gated, encoding)
        };
        if let Some(path) = path_of(&uri).filter(|_| !stub) {
            diagnostics.extend(dimming(&index.dimmed(&path), scope, &analysed, encoding));
        }
        // Asked again, immediately before the send: `analyse_current` refuses
        // to start a walk for a version already superseded, and this is the
        // other end of the same claim, for one that was overtaken while it ran
        // (`rule:ide/the-server-is-synchronous`).
        if documents.is_current(&uri, analysed.version) {
            let version = Some(analysed.version);
            // Recorded, so a settle that changes nothing sends nothing again.
            let moved = documents.sent_moved(&uri, sent_digest(version, &diagnostics));
            if moved || sends == Sends::All {
                send(connection, &uri, version, diagnostics)?;
            }
        }
        // Kept for the requests that follow, which read this version too.
        documents.keep(&uri, analysed);
    }

    // After the sends, so the client waits on no disk write.
    documents.save_settled();
    Ok(())
}

/// Sends one `textDocument/publishDiagnostics`.
///
/// `version` is the one the analysis read, so a client can tell an answer about
/// the buffer on screen from one about the keystroke before it. `None` is a
/// retraction, which is about no version at all.
///
/// # Errors
///
/// As [`publish`].
fn send(
    connection: &Connection,
    uri: &Uri,
    version: Option<i32>,
    diagnostics: Vec<lsp_types::Diagnostic>,
) -> Result<(), ServerError> {
    let params = PublishDiagnosticsParams::new(uri.clone(), diagnostics, version);
    let notification = Notification::new(PublishDiagnostics::METHOD.to_owned(), params);
    connection.sender.send(notification.into())?;
    Ok(())
}

/// The work a request does, measured where the index it reads is built.
#[cfg(test)]
mod work {
    use super::{CheckScope, Client, CompletionFiles, Documents, SymbolIndex, analyse, uri_of};
    use nvs_diagnostics::PositionEncoding;

    /// The paths a completion at a bare name makes canonical, over a workspace
    /// of `files` indexed files besides the open one.
    fn resolved_by_a_completion(files: usize) -> u64 {
        let dir = nvs_repo::scratch("lsp-completion-resolves");
        for n in 0..files {
            let text = format!("<?nvs\nnamespace App;\nclass Kind{n} {{}}\n");
            std::fs::write(dir.join(format!("Kind{n}.nvs")), text).expect("a scratch write");
        }
        let entry = dir.join("main.nvs");
        let source = "<?nvs\nnamespace App;\nKin\n";
        std::fs::write(&entry, source).expect("a scratch write");
        let uri = uri_of(&entry).expect("a test path is UTF-8");
        let mut documents = Documents::new();
        documents.open(uri.clone(), 1, source.to_owned());
        let analysed = analyse(&documents, &uri).expect("an open document analyses");
        let index = SymbolIndex::build(&documents, CheckScope::Workspace, Some(&dir));
        let at = u32::try_from(source.len() - 1).expect("a short document");
        let before = nvs_diagnostics::work::so_far();
        let items = crate::completion::at(
            &analysed,
            &documents,
            &index,
            &CompletionFiles::default(),
            at,
            Client::default(),
            PositionEncoding::Utf8,
        );
        let resolved = (nvs_diagnostics::work::so_far() - before).resolved;
        let last = format!("Kind{}", files - 1);
        assert!(
            items.iter().any(|item| item.label == last),
            "the index's types are offered"
        );
        resolved
    }

    /// A completion at a bare name lists every type the index holds, and reads
    /// each one off the stored entries. So the paths it resolves do not grow
    /// with the files the index holds.
    #[test]
    fn a_completion_resolves_no_indexed_path_again() {
        let few = resolved_by_a_completion(2);
        let many = resolved_by_a_completion(40);
        assert_eq!(few, many, "a completion resolved an indexed path again");
        assert!(many <= 2, "a completion resolved {many} paths");
    }

    /// A watcher event for a closed file starts no turn only when the file's
    /// text is the one its record was built from. Two events over the same
    /// text both start a turn while the record is of another text: the turn
    /// of the first may have read a text written after it was judged.
    #[test]
    fn an_event_starts_no_turn_only_over_the_text_its_record_was_built_from() {
        use nvs_config::cache::content_hash;
        let dir = nvs_repo::scratch("lsp-source-texts");
        let path = dir.join("Helper.nvs");
        let named = || vec![path.clone()];
        let before = "<?nvs\n";
        let after = "<?nvs\necho 1;\n";
        std::fs::write(&path, after).expect("a scratch write");
        let of_before = |_: &std::path::Path| Some(content_hash(before.as_bytes()));
        assert_eq!(super::moved_sources(named(), of_before), named());
        assert_eq!(super::moved_sources(named(), of_before), named());
        let of_after = |_: &std::path::Path| Some(content_hash(after.as_bytes()));
        assert!(super::moved_sources(named(), of_after).is_empty());
        assert_eq!(super::moved_sources(named(), |_| None), named());
        std::fs::remove_file(&path).expect("a scratch delete");
        assert_eq!(super::moved_sources(named(), of_after), named());
    }

    /// A watcher event with no path is a rescan, so it is not taken for an
    /// event over closed sources whose texts did not move.
    #[test]
    fn a_rescan_is_not_an_event_over_closed_sources() {
        let params = serde_json::json!({ "changes": [] });
        assert!(!super::names_only_closed_sources(
            &params,
            &super::Documents::default()
        ));
    }

    /// A watcher burst forwarded after the client's `shutdown` is skipped, and
    /// the server still ends at `exit` (`walk.rs` read it as a protocol error).
    #[test]
    fn a_watcher_event_after_shutdown_is_skipped() {
        use lsp_server::{Connection, Message, Notification, Request, RequestId};
        let (server, client) = Connection::memory();
        let request = Request::new(RequestId::from(1), "shutdown".to_owned(), ());
        let late = Notification::new(
            "workspace/didChangeWatchedFiles".to_owned(),
            serde_json::json!({ "changes": [] }),
        );
        let exit = Notification::new("exit".to_owned(), ());
        client.sender.send(late.into()).expect("the server reads");
        client.sender.send(exit.into()).expect("the server reads");
        let mut backlog = std::collections::VecDeque::new();
        let ended = super::shut_down(&server, &mut backlog, &request);
        assert!(matches!(ended, Ok(true)), "the server ends at `exit`");
        assert!(matches!(
            client.receiver.try_recv(),
            Ok(Message::Response(answer)) if answer.id == RequestId::from(1)
        ));
    }
}
