//! `kind: "connection"`: a WebSocket or event stream connection's open and its close, with a
//! bounded sample of its frames (`rule:concurrency/a-connection-is-a-root-isolate`).
//!
//! A [`Connecting`] is made where a connection's isolate starts, only when `[debug] store` is on
//! for it, and writes the `open` line at once. It lives on the connection's context
//! ([`crate::Ctx::record_connection`]), counts each frame each way, and keeps the first
//! [`SAMPLE_MAX`] each way, each cut to [`FRAME_MAX`] bytes, in `development` only. It writes the
//! `close` line when it is dropped, so a connection the scheduler unwound writes its close too,
//! with the cause `cancelled`.
//!
//! **What it spends:** per open connection whose request is recorded, one [`Connecting`], and in
//! `development` at most `2 * SAMPLE_MAX * FRAME_MAX` bytes of frames, 64 KiB, until it closes.
//! Nothing in production but the counts, and nothing where the store is off.

use serde::{Deserialize, Serialize};

use super::{Record, Store, encoded, record_under, unix_micros};

/// The most frames each way a connection's record keeps: the first ones.
pub const SAMPLE_MAX: usize = 32;
/// The most bytes of one kept frame.
pub const FRAME_MAX: usize = 1 << 10;

/// Which door a connection came through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionOf {
    /// A `Core\Socket::upgrade` WebSocket.
    Websocket,
    /// A `Core\Sse::upgrade` event stream.
    EventStream,
}

impl ConnectionOf {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Websocket => "websocket",
            Self::EventStream => "event_stream",
        }
    }
}

/// Which line of a connection this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionPhase {
    /// Written when its isolate starts.
    Open,
    /// Written when its isolate ends, however it ended.
    Close,
}

impl ConnectionPhase {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Close => "close",
        }
    }
}

/// Why a connection closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseCause {
    /// The client closed it, or went away.
    Peer,
    /// The handler returned while the client was still there.
    Returned,
    /// The handler threw and did not catch it.
    Error,
    /// A limit, such as `cpu_time` or `memory`, stopped it.
    Limit,
    /// The server stopped it, at a shutdown or a cancellation.
    Cancelled,
}

impl CloseCause {
    /// The name a line and the index write.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peer => "peer",
            Self::Returned => "returned",
            Self::Error => "error",
            Self::Limit => "limit",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Which way a frame went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameWay {
    /// From the client to the program.
    In,
    /// From the program to the client.
    Out,
}

/// One kept frame of a [`Connection`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionFrame {
    /// Which way it went.
    pub way: FrameWay,
    /// When, in Unix microseconds.
    pub at_us: u64,
    /// Its whole length in bytes.
    pub size: u64,
    /// Its first [`FRAME_MAX`] bytes, when they are UTF-8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Its first [`FRAME_MAX`] bytes as base64, when they are not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    /// Whether the frame was longer than what is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// `kind: "connection"`: one line of a connection, under the upgrading request's trace id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// The upgrading request's span id, as its `request` line has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<String>,
    /// Which door it came through.
    pub of: ConnectionOf,
    /// The upgrading request's route, or its path where no route matched.
    pub route: String,
    /// Whether this is its open or its close.
    pub phase: ConnectionPhase,
    /// When it opened, in Unix microseconds.
    pub start_us: u64,
    /// How long it was open, in microseconds. `0` on the open line.
    #[serde(default)]
    pub duration_us: u64,
    /// The frames the client sent.
    #[serde(default)]
    pub frames_in: u64,
    /// The frames the program sent.
    #[serde(default)]
    pub frames_out: u64,
    /// Why it closed. `None` on the open line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CloseCause>,
    /// The first line of the error or the limit that closed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The first [`SAMPLE_MAX`] frames each way, in `development` only, on the close line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<ConnectionFrame>,
}

/// One open connection's record, while it is open. See the module doc.
#[derive(Debug)]
pub struct Connecting {
    store: Store,
    trace: crate::TraceContext,
    line: Connection,
    kept_in: usize,
    kept_out: usize,
}

impl Connecting {
    /// Starts the record of a connection of kind `of` that the request `trace` on `route` opened,
    /// and writes its `open` line.
    #[must_use]
    pub fn open(store: Store, trace: crate::TraceContext, of: ConnectionOf, route: String) -> Self {
        let line = Connection {
            span: Some(trace.span_id_hex()),
            of,
            route,
            phase: ConnectionPhase::Open,
            start_us: unix_micros(std::time::SystemTime::now()),
            duration_us: 0,
            frames_in: 0,
            frames_out: 0,
            cause: None,
            message: None,
            frames: Vec::new(),
        };
        record_under(store, &trace, Record::Connection(Box::new(line.clone())));
        Self {
            store,
            trace,
            line,
            kept_in: 0,
            kept_out: 0,
        }
    }

    /// Counts one frame that went `way`, and keeps its first [`FRAME_MAX`] bytes while fewer than
    /// [`SAMPLE_MAX`] frames that way are kept, in `development`.
    pub fn frame(&mut self, way: FrameWay, bytes: &[u8]) {
        let kept = match way {
            FrameWay::In => {
                self.line.frames_in += 1;
                &mut self.kept_in
            }
            FrameWay::Out => {
                self.line.frames_out += 1;
                &mut self.kept_out
            }
        };
        if !self.store.development || *kept >= SAMPLE_MAX {
            return;
        }
        *kept += 1;
        let mut end = bytes.len().min(FRAME_MAX);
        // A cut inside a UTF-8 character ends before it, so text stays text.
        while end < bytes.len() && end > 0 && (0x80..0xC0).contains(&bytes[end]) {
            end -= 1;
        }
        let (text, base64) = encoded(&bytes[..end]);
        self.line.frames.push(ConnectionFrame {
            way,
            at_us: unix_micros(std::time::SystemTime::now()),
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            text,
            base64,
            cut: end < bytes.len(),
        });
    }

    /// Notes why it is closing. The first cause noted is kept, so the client's close outlasts
    /// the handler's return that follows it. A `message` is cut to its first line.
    pub fn closing(&mut self, cause: CloseCause, message: Option<&str>) {
        if self.line.cause.is_none() {
            self.line.cause = Some(cause);
            self.line.message = message.map(super::first_line);
        }
    }

    /// The record as its `close` line would be written now.
    #[must_use]
    pub fn line(&self) -> &Connection {
        &self.line
    }
}

impl Drop for Connecting {
    /// Writes the `close` line. A connection nobody noted a cause for was unwound by the server.
    fn drop(&mut self) {
        let mut line = std::mem::replace(
            &mut self.line,
            Connection {
                span: None,
                of: ConnectionOf::Websocket,
                route: String::new(),
                phase: ConnectionPhase::Close,
                start_us: 0,
                duration_us: 0,
                frames_in: 0,
                frames_out: 0,
                cause: None,
                message: None,
                frames: Vec::new(),
            },
        );
        line.phase = ConnectionPhase::Close;
        line.cause.get_or_insert(CloseCause::Cancelled);
        line.duration_us = unix_micros(std::time::SystemTime::now()).saturating_sub(line.start_us);
        record_under(self.store, &self.trace, Record::Connection(Box::new(line)));
    }
}
