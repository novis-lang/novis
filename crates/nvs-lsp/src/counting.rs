//! What each message cost the server, logged when the client asks for it.
//!
//! A client that sends `initializationOptions.count.work = true` gets one
//! `window/logMessage` at the `Log` level after each message the server took
//! off the channel, once the next message is taken:
//!
//! ```text
//! message work: textDocument/hover; index parsed=0 checked=0 lowered=0 resolved=0 … store_writes=0; thread parsed=0 checked=0 lowered=0 resolved=0 … store_writes=0
//! ```
//!
//! The `index` part is what [`SymbolIndex::work`] grew by, which counts the
//! analyses the index filed, whichever thread ran them. The `thread` part is
//! every analysis this thread ran, the index's included, with the files it
//! parsed, checked and lowered for its warnings ([`analysed`]) and what
//! [`nvs_diagnostics::work`] counted. `parsed` is the analyses' own count, so
//! the file counts follow it without theirs. So an open document's own check
//! is in the `thread` part, and so is every scan of the index a reader made.
//! A notification's work runs until the next message is taken, so the work an
//! edit queued and the loop settled while the server was idle is the edit's. A
//! request's work ends where the loop next settles on an idle turn, and that
//! work is logged on a line of its own, named `idle` ([`Counting::idle`]).
//!
//! `crates/nvs-lsp/tests/walk.rs` compares these lines at two project sizes,
//! and `bun nv lsp-start --walk` prints them per method
//! (`rule:testing/bench-counters`). They are counts, the same on every machine,
//! and carry no time.
//!
//! Cost: two thread-local adds per analysis, beside an analysis's parse and
//! check. Nothing else when the client did not ask, which is every editor.
//! When it asked, one log message per message, and two readings of the
//! counters.

use std::cell::Cell;

use lsp_server::{Connection, Message, Notification};
use lsp_types::notification::{LogMessage, Notification as _};
use lsp_types::{LogMessageParams, MessageType};

use crate::{SymbolIndex, Work};

/// The prefix of every line this module logs.
pub const PREFIX: &str = "message work: ";

thread_local! {
    /// The files every analysis on this thread parsed, checked and lowered.
    static ANALYSED: Cell<(usize, usize, usize)> = const { Cell::new((0, 0, 0)) };
}

/// Counts one analysis's parsed, checked and lowered files on this thread.
pub(crate) fn analysed(work: Work) {
    ANALYSED.with(|counts| {
        let (parsed, checked, lowered) = counts.get();
        counts.set((
            parsed.wrapping_add(work.parsed),
            checked.wrapping_add(work.checked),
            lowered.wrapping_add(work.lowered),
        ));
    });
}

/// What this thread counted so far: its analyses' parsed, checked and lowered
/// files, and its file and index work.
fn thread() -> Work {
    let (parsed, checked, lowered) = ANALYSED.with(Cell::get);
    Work {
        parsed,
        checked,
        lowered,
        planned: 0,
        files: nvs_diagnostics::work::so_far(),
    }
}

/// The message being counted, and the index's and this thread's readings
/// when it was taken.
#[derive(Debug, Default)]
pub(crate) struct Counting {
    open: Option<(String, Work, Work)>,
    /// Whether the message being counted is a request.
    request: bool,
}

impl Counting {
    /// Logs the work of the message taken before `message`, and starts
    /// counting `message`'s.
    pub(crate) fn next(
        &mut self,
        connection: &Connection,
        index: &SymbolIndex,
        message: &Message,
    ) -> Result<(), crate::ServerError> {
        let now = self.close(connection, index)?;
        let method = match message {
            Message::Request(request) => request.method.clone(),
            Message::Notification(notification) => notification.method.clone(),
            Message::Response(_) => "response".to_owned(),
        };
        self.open = Some((method, now.0, now.1));
        self.request = matches!(message, Message::Request(_));
        Ok(())
    }

    /// Logs the work of the message being counted, when one is, and counts
    /// none after it. Returns the work counted so far.
    fn close(
        &mut self,
        connection: &Connection,
        index: &SymbolIndex,
    ) -> Result<(Work, Work), crate::ServerError> {
        let now = (index.work(), thread());
        if let Some((method, index_before, thread_before)) = self.open.take() {
            let line = format!(
                "{PREFIX}{method}; index {}; thread {}",
                grown(index_before, now.0),
                grown(thread_before, now.1)
            );
            connection.sender.send(
                Notification::new(
                    LogMessage::METHOD.to_owned(),
                    LogMessageParams {
                        typ: MessageType::LOG,
                        message: line,
                    },
                )
                .into(),
            )?;
        }
        Ok(now)
    }

    /// Logs the work of the request being counted, when one is, before the
    /// loop settles waiting entries on an idle turn. That work goes on a line
    /// of its own, named [`IDLE`], so a request's line is the work it did
    /// itself. An edit's line keeps the idle work after it.
    pub(crate) fn idle(
        &mut self,
        connection: &Connection,
        index: &SymbolIndex,
    ) -> Result<(), crate::ServerError> {
        if self.open.is_some() && self.request {
            self.next(
                connection,
                index,
                &Message::Notification(Notification::new(IDLE.to_owned(), ())),
            )?;
        }
        Ok(())
    }
}

/// The method of the line that counts the idle work after a request.
pub const IDLE: &str = "idle";

/// How the line starts that the server logs when, at rest, it gave its freed
/// memory back to the system ([`Counting::rested`]). `; live <bytes>` follows,
/// and `; committed <bytes>` in a build on mimalloc.
pub const RESTED: &str = "at rest: freed memory returned";

impl Counting {
    /// Logs [`RESTED`], so a client that measures memory reads it after the
    /// server gave its freed pages back, and the bytes the process's heap
    /// holds live then, and
    /// what the heap holds from the system
    /// ([`nvs_runtime::budget::heap_committed`]).
    ///
    /// The live bytes tell what the server keeps from what the allocator
    /// keeps: a walk of `bun nv lsp-start` held them flat while the resident
    /// memory rose by mimalloc's kept pages. The figure is
    /// [`nvs_runtime::budget::process_live_bytes`], the sum of every thread's
    /// balance, exact once no thread allocates. The published gauges were
    /// stale by up to a step for each thread that runs, and the stdio threads
    /// never publish at rest, so two rests with the same live blocks read up
    /// to 0.8 MB apart.
    pub(crate) fn rested(&self, connection: &Connection) -> Result<(), crate::ServerError> {
        let live = nvs_runtime::budget::process_live_bytes();
        let committed = nvs_runtime::budget::heap_committed()
            .map(|bytes| format!("; committed {bytes}"))
            .unwrap_or_default();
        log(connection, format!("{RESTED}; live {live}{committed}"))
    }

    /// Logs [`SHORT_IDLE`] once the short idle freed the server's warm state:
    /// how many files the change graph still keeps a parse of, how many
    /// worker threads run, and the bytes the process's heap holds live.
    pub(crate) fn short_idle(
        &self,
        connection: &Connection,
        files: usize,
        workers: usize,
    ) -> Result<(), crate::ServerError> {
        let live = nvs_runtime::budget::process_live_bytes();
        log(
            connection,
            format!("{SHORT_IDLE}; files {files}; workers {workers}; live {live}"),
        )
    }

    /// Logs the work of the last message, and then [`LONG_IDLE`] once the long
    /// idle freed the whole analysis state, with the bytes the process's heap
    /// holds live. Nothing of the last message stays counted.
    pub(crate) fn long_idle(
        &mut self,
        connection: &Connection,
        index: &SymbolIndex,
    ) -> Result<(), crate::ServerError> {
        self.close(connection, index)?;
        crate::server::dump_blocks("blocks");
        let live = nvs_runtime::budget::process_live_bytes();
        log(connection, format!("{LONG_IDLE}; live {live}"))
    }
}

/// How the line starts that the server logs after the long idle freed its
/// whole analysis state ([`Counting::long_idle`]). `; live <bytes>` follows.
pub const LONG_IDLE: &str = "long idle: analysis state dropped";

/// How the line starts that the server logs after the short idle freed its
/// warm state ([`Counting::short_idle`]). `; files <n>; workers <n>; live
/// <bytes>` follows.
pub const SHORT_IDLE: &str = "short idle: warm state freed";

/// Sends `message` to the client as a `window/logMessage` at the `Log` level.
fn log(connection: &Connection, message: String) -> Result<(), crate::ServerError> {
    connection.sender.send(
        Notification::new(
            LogMessage::METHOD.to_owned(),
            LogMessageParams {
                typ: MessageType::LOG,
                message,
            },
        )
        .into(),
    )?;
    Ok(())
}

/// What the work grew by from `before` to `after`, spelled
/// `parsed=… checked=… lowered=… <the file counts>`. A count of the index that went down
/// belongs to an index built again since `before`, and its whole value is the
/// growth. This thread's counts never go down.
fn grown(before: Work, after: Work) -> String {
    let parsed = after
        .parsed
        .checked_sub(before.parsed)
        .unwrap_or(after.parsed);
    let checked = after
        .checked
        .checked_sub(before.checked)
        .unwrap_or(after.checked);
    let lowered = after
        .lowered
        .checked_sub(before.lowered)
        .unwrap_or(after.lowered);
    let files =
        if after.files.loaded >= before.files.loaded && after.files.read >= before.files.read {
            after.files - before.files
        } else {
            after.files
        };
    format!(
        "parsed={parsed} checked={checked} lowered={lowered} {}",
        files.without_parsed()
    )
}
