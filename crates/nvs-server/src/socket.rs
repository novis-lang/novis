//! `rule:concurrency/a-connection-is-a-root-isolate`'s
//! framing: the connection `hyper` handed back, as the peer a connection
//! isolate holds.
//!
//! Everything above this module is HTTP and everything below it is a socket.
//! What happens in between is one exchange — the `101` [`crate::serve`] writes
//! and the frames this module reads and writes over the same descriptor — and
//! the two halves are together here because the accept key and the codec are
//! the same crate's, so a server that answered one and framed the other would
//! be two implementations of one RFC.
//!
//! # `tungstenite`, synchronous, with no adapter
//!
//! The goal's standing decision, and the workspace `Cargo.toml`'s entry is
//! where it is argued. What makes a *synchronous* codec the right one here is
//! [`nvs_host::NvsConnection`]: its `Read` and `Write` park the coroutine instead of
//! blocking the core, so a `read()` that finds nothing suspends the isolate's
//! own task and resumes inside the same call. `rule:concurrency/a-connection-is-a-loop`'s
//! straight-line `while (var $msg = $conn->receive())` is what that buys, and it is why nothing in this
//! module has a `poll`, a waker or a state machine — [`crate::io`]'s adapter
//! exists because `hyper` is `async`, and this one is not.
//!
//! # What `hyper` had already read
//!
//! An upgrade hands back the stream **and** whatever bytes were read past the
//! request head, which for a peer that wrote its first frame without waiting
//! for the `101` is a frame. [`Prefixed`] is the whole of that: a buffer that
//! is drained before the descriptor is touched, and then never again. Dropping
//! those bytes instead would lose exactly one frame, at the start of every
//! connection whose client pipelined — a fault that reproduces on nobody's
//! machine and everybody's load balancer.
//!
//! # What it spends
//!
//! **[`READ_BUFFER`] per open connection**, the codec's input buffer. The codec
//! reads whole chunks off the socket and not a frame header at a time. Before
//! each read it writes zeros over the free part of the buffer, up to this size.
//! So its own default of 128 KiB cost every small message 128 KiB of zeros. A
//! frame that is larger than the buffer gets one block of its own size, which is
//! read in steps of this size: a message of 8 MiB takes up to 512 reads. The
//! buffer is charged to the connection and is O(connections in flight), not
//! O(frames served).
//! The prefix beside it is whatever `hyper` had already read — a frame at the
//! most, released the first time the codec drains it. The codec's write
//! buffer holds what a send could not get out, and that is one frame at the
//! most, however many sends a program makes to a peer that stopped reading
//! (`Framed`'s `send`).
//!
//! # The clock, and who winds it
//!
//! [`crate::io::ConnectionIo::into_stream`] hands the stream over with **no**
//! deadline on purpose — the response wait it was under is not the bound a
//! WebSocket wants — and this module is what arms the new one. Every wait a
//! connection takes is bounded here rather than in the isolate above it,
//! because `nvs_host::NvsStream` carries one deadline for the descriptor and
//! this is the last object that holds the descriptor. [`crate::bounds`] is
//! where the numbers and their reasoning live; what happens at each of them is
//! [`Framed`]'s own doc.
//!
//! A timeout is therefore **not** an error a program sees on `receive()`: an
//! idle or expired connection is closed with its code and answers `None`, which
//! is `receive()`'s `null` and the condition every connection loop already ends on. A
//! `send` that times out is the one that throws, because
//! `rule:concurrency/a-connection-is-a-loop` says it does and
//! because a program that could not tell a delivered frame from an abandoned
//! one has no way to be correct.

use std::io::{Read, Write};
use std::time::Instant;

use nvs_host::NvsConnection;
use nvs_runtime::{Closing, PeerError, PeerFrame, PeerSocket, Received};
use tungstenite::Message;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{Role, WebSocket};

use crate::bounds::{Connection, Slot};
use crate::serve::Draining;

/// The codec's input buffer, and the most it reads at once. The module docs'
/// *What it spends* section has the reason.
const READ_BUFFER: usize = 16 * 1024;

/// RFC 6455's `Sec-WebSocket-Accept` for the key the opening carried.
///
/// One line of this module's crate rather than a `sha1` and a `base64` of our
/// own: the value is a hash of the peer's key and a constant GUID, and the
/// place that gets it wrong is not the arithmetic but the constant.
#[must_use]
pub fn accept_key(request_key: &[u8]) -> String {
    tungstenite::handshake::derive_accept_key(request_key)
}

/// The stream a WebSocket is framed over: what `hyper` read past the request
/// head first, and then the socket.
///
/// A type rather than a check at every read, because the prefix is empty for
/// every connection but the one that pipelined and a branch that is almost
/// never taken is exactly the branch that is never tested. Here it is the same
/// code path either way.
#[derive(Debug)]
pub struct Prefixed {
    /// What `hyper` had already read, and how much of it has been handed on.
    /// Emptied once and never refilled.
    read: std::io::Cursor<Vec<u8>>,
    /// The connection itself, from the first byte the prefix does not answer.
    stream: NvsConnection,
}

impl Prefixed {
    /// Bounds every wait on the descriptor by `at`.
    ///
    /// The prefix is not bounded and does not need to be: it is bytes already
    /// in memory, so a read that the cursor answers takes no wait at all.
    fn set_deadline(&mut self, at: Instant) {
        self.stream.set_deadline(Some(at));
    }

    /// [`NvsConnection::cut_at_drain`] on the descriptor. The prefix is bytes
    /// already in memory, and no wait is ever taken on it.
    fn cut_at_drain(&mut self, drain: &nvs_runtime::Drain) -> Option<nvs_runtime::DrainWake> {
        self.stream.cut_at_drain(drain)
    }

    /// [`NvsConnection::cut_once`] on the descriptor, for the same reason.
    fn cut_once(&mut self) -> Option<nvs_runtime::Interrupt> {
        self.stream.cut_once()
    }

    /// Whether the prefix still has bytes nobody has read.
    fn buffered(&self) -> bool {
        // Widening: a cursor's position is a `u64` and the buffer is a `Vec`,
        // so the comparison is between the two spellings of one length.
        self.read.position() < self.read.get_ref().len() as u64
    }
}

impl Read for Prefixed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.buffered() {
            return self.read.read(buf);
        }
        self.stream.read(buf)
    }
}

impl Write for Prefixed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// The framed connection, as `rule:concurrency/a-connection-is-a-root-isolate`
/// 's peer.
///
/// It owns the descriptor from the `101` onwards: dropping it closes the
/// socket, which is what makes a connection isolate's teardown the connection's
/// end with no second path to keep in step. It owns the connection's clock
/// (`rule:concurrency/connection-bounds-are-finite`) for the same
/// reason — the descriptor's deadline is one field of one stream, and this is
/// the last object that holds it.
#[derive(Debug)]
pub struct Framed {
    /// The codec, already carrying the frame and message size bounds as its own config.
    socket: WebSocket<Prefixed>,
    /// `rule:concurrency/connection-bounds-are-finite`'s numbers for this
    /// connection, copied at the `101`.
    bounds: Connection,
    /// When [`Connection::lifetime`] runs out, computed once so that every wait
    /// is capped by the same instant rather than by a duration re-measured from
    /// whenever it was asked.
    expires_at: Instant,
    /// This connection's place under [`Connection::max_open`], or `None` for a
    /// connection the process had no room for. Held here so the count falls
    /// exactly when the descriptor does.
    slot: Option<Slot>,
    /// The drain of the server that accepted this connection —
    /// `rule:concurrency/a-drain-closes-a-connection-cleanly`, read by
    /// [`PeerSocket::receive`] and by nothing else here.
    ///
    /// A handle on the *server's* bit rather than the process's, because a
    /// process may run more than one accept loop and only the one that took
    /// this connection is entitled to end it
    /// ([`nvs_runtime::drain`] owns that distinction).
    draining: Draining,
    /// The wake that ends a `receive` parked on the peer the moment the drain
    /// begins, registered by the first `receive` on the task the program runs
    /// on and held for the connection's life ([`PeerSocket::receive`]).
    cut: Option<nvs_runtime::DrainWake>,
    /// The instant from which a `send` throws, filled the first time any
    /// operation here reads the drain begun: that instant plus
    /// [`Connection::drain`]. `None` on a server still serving
    /// ([`PeerSocket::drain_deadline`]).
    closing_at: Option<Instant>,
    /// Whether the last `send` failed with its frame still in the codec's
    /// write buffer, which is what [`PeerSocket::send`] reads to queue no
    /// second frame behind it.
    stalled: bool,
}

impl Framed {
    /// Takes the stream an upgrade handed back and frames it, server-side,
    /// inside `bounds`.
    ///
    /// `Role::Server` is not a detail: it decides that outgoing frames are
    /// unmasked and that an incoming unmasked frame is a protocol error, which
    /// is RFC 6455's own asymmetry and the half a peer cannot lie its way out
    /// of.
    ///
    /// **The size bounds are handed to the codec and the time bounds are not**,
    /// because `tungstenite` is what reassembles a message and this module is
    /// what owns the descriptor's clock. Passing a config at all is the point:
    /// the crate's own defaults are 16 MiB and 64 MiB, and
    /// [`Connection::default`] is where it is argued that a connection given
    /// 8 MiB may not be handed either.
    ///
    /// A connection this process has no room for is framed anyway and reports
    /// [`Self::admitted`] as `false`. Refusing before framing would leave the
    /// caller a raw descriptor and no way to say why it is closing, and
    /// `rule:concurrency/connection-bounds-are-finite` asks for a defined close rather than a reset.
    #[must_use]
    pub fn new(
        stream: NvsConnection,
        already_read: Vec<u8>,
        bounds: Connection,
        draining: Draining,
    ) -> Self {
        let prefixed = Prefixed {
            read: std::io::Cursor::new(already_read),
            stream,
        };
        let config = WebSocketConfig::default()
            .read_buffer_size(READ_BUFFER)
            .max_frame_size(Some(bounds.frame))
            .max_message_size(Some(bounds.message));
        Self {
            socket: WebSocket::from_raw_socket(prefixed, Role::Server, Some(config)),
            bounds,
            expires_at: Instant::now() + bounds.lifetime,
            slot: Slot::take(bounds.max_open),
            draining,
            cut: None,
            closing_at: None,
            stalled: false,
        }
    }

    /// Whether this process had a place for this connection under
    /// [`Connection::max_open`].
    ///
    /// A caller that reads `false` owes the peer a
    /// [`Closing::AtCapacity`] close and must start no isolate: the whole
    /// saving of the ceiling is the isolate that is not allocated.
    #[must_use]
    pub fn admitted(&self) -> bool {
        self.slot.is_some()
    }

    /// Tells the peer [`Closing::AtCapacity`] and drops the descriptor.
    ///
    /// An inherent method rather than the caller reaching for
    /// [`nvs_runtime::PeerSocket::close`], because this is the one close taken
    /// by a caller that never hands the socket to an isolate — and importing
    /// the whole seam trait into [`crate::serve`] to spell one refusal would
    /// put `receive` and `send` in scope in the module that must never call
    /// either.
    pub fn refuse(mut self) {
        self.close(Closing::AtCapacity);
    }

    /// Bounds the next wait by `window`, or by the lifetime where that is
    /// sooner.
    ///
    /// The lifetime cap is what makes [`Connection::lifetime`] a bound at all:
    /// a connection that speaks every minute would otherwise re-arm the idle
    /// window forever and never reach its own expiry. The drain is not an
    /// instant here: it ends a parked `receive` through the cut
    /// [`PeerSocket::receive`] registers, and a `send` past the drain deadline
    /// throws before it starts ([`PeerSocket::send`]) — one in flight is never
    /// cut, because `rule:concurrency/a-connection-is-a-loop` makes a send timeout
    /// the one failure a program has to
    /// see and a half-written frame tells the peer nothing.
    ///
    /// The scheduler bounds the park by the tree's wall deadline, where it has
    /// one (`rule:errors/on-limit`).
    fn arm(&mut self, window: std::time::Duration) {
        self.arm_until(Instant::now() + window);
    }

    /// Bounds the next wait by `at`, or by the lifetime where that is sooner.
    /// A `receive` arms the one idle instant it fixed when it started to wait.
    fn arm_until(&mut self, at: Instant) {
        self.socket.get_mut().set_deadline(at.min(self.expires_at));
    }

    /// Closes the connection on the lifetime once it has passed, and says
    /// whether it did. Read where an operation starts, so a peer whose frames
    /// keep arriving cannot carry a connection past [`Connection::lifetime`].
    fn expired(&mut self) -> bool {
        let over = Instant::now() >= self.expires_at;
        if over {
            self.close(Closing::Expired);
        }
        over
    }

    /// Closes the connection on the idle window once `idle_at` has passed, and
    /// says whether it did. Read after a frame that is not a message.
    fn idle_past(&mut self, idle_at: Instant) -> bool {
        let over = Instant::now() >= idle_at;
        if over {
            self.close(Closing::Idle);
        }
        over
    }

    /// Which bound an error met: [`Closing::TooLarge`] for a frame or message
    /// over its cap, else which of the two clocks, idle or lifetime, a
    /// `TimedOut` was. `None` for an error that is not a bound.
    ///
    /// Read off the *deadlines* rather than off which window was armed, because
    /// [`Self::arm`] hands the stream one instant and the stream reports one
    /// kind — so the question "was that the lifetime" is answered by asking the
    /// lifetime, and everything else is the idle window by construction.
    fn expiry(&self, error: &tungstenite::Error) -> Option<Closing> {
        // A frame or message over its cap is a bound met as well, and the
        // codec has already dropped what it read of it.
        if matches!(error, tungstenite::Error::Capacity(_)) {
            return Some(Closing::TooLarge);
        }
        let tungstenite::Error::Io(io) = error else {
            return None;
        };
        if io.kind() != std::io::ErrorKind::TimedOut {
            return None;
        }
        Some(if Instant::now() >= self.expires_at {
            Closing::Expired
        } else {
            Closing::Idle
        })
    }
}

/// Asks the memory limit for the copy of a message of `len` bytes.
///
/// The codec still has the message while it is copied, so the connection holds
/// it twice. `max_message` may be larger than what the connection has left.
///
/// # Errors
///
/// A refusal, which has recorded the breach: `Core\Socket::receive` ends the
/// connection with the limit's `FATAL`.
fn affords_copy(len: usize) -> Result<(), PeerError> {
    if nvs_runtime::budget::affords(len) {
        return Ok(());
    }
    Err(PeerError::new(
        "the message does not fit in the connection's memory limit",
    ))
}

/// Whatever the codec or the socket said, in the one shape the seam carries.
fn failed(error: &tungstenite::Error) -> PeerError {
    PeerError::new(error.to_string())
}

impl PeerSocket for Framed {
    /// The next frame the peer sent, parking the isolate's task until one
    /// arrives.
    ///
    /// **A ping is answered and not reported.** `tungstenite` queues the pong
    /// itself and hands the ping up anyway; a program has no use for either, so
    /// this reads again rather than making every loop in every application
    /// filter control frames it did not ask about. A close — orderly, or the
    /// socket ending under us — is `None`, which is `receive()`'s `null`
    /// (`rule:concurrency/a-connection-is-a-loop`).
    ///
    /// **Only a message restarts the idle window.** The idle instant is fixed
    /// once, when the call starts to wait, and a ping, a pong, an empty
    /// fragment or a wake that was not an interrupt keeps it. A peer that sends
    /// only control frames is closed with [`Closing::Idle`] when the instant
    /// passes: after the frame that found it passed, or, for a message that
    /// never ends, at the stream's streak check (`nvs_host::NvsStream`'s
    /// `STREAK`), which reads the same instant within sixteen reads. A client
    /// keeps a quiet connection by sending a message
    /// (`rule:concurrency/connection-bounds-are-finite`).
    ///
    /// The idle and lifetime timeouts end the connection here rather than reporting one:
    /// the peer is told [`Closing::Idle`] or [`Closing::Expired`] and the
    /// member answers `None`, so a program's loop ends exactly as it does on an
    /// ordinary disconnect. A connection closed on the clock is not a fault of
    /// the program's, and there is nothing for it to catch.
    ///
    /// # The drain's shutdown, and why it is a close taken here
    ///
    /// **A drained server's connections are closed by their own loops, and not
    /// by the accept loop that spawned them.**
    /// `rule:concurrency/a-drain-closes-a-connection-cleanly` asks a
    /// shutdown and a reload to leave the peer "a clean close rather
    /// than a reset", and both ways of reaching one from outside are refused.
    /// Cancelling the connection isolate tears its task down at its next
    /// safepoint (`nvs_host::scheduler::cancel_task`), which is the path a
    /// panicking isolate already takes and which `nvs_host::isolate`'s close
    /// branch records as giving the peer exactly the reset this bullet exists
    /// to replace. And there is no second handle to write a frame through: the
    /// socket moved into the isolate at the `101`, and on one core the only
    /// task that may touch it is the one holding it. So the close is taken
    /// here, by the program's own `receive`, and it is
    /// [`Closing::ShuttingDown`].
    ///
    /// **It is taken the moment the drain is seen, not after a period**
    /// (`rule:concurrency/a-drain-closes-a-connection-cleanly`): a program in
    /// `receive` is waiting for its peer and has nothing to finish, so a
    /// period would hold the stop for a connection doing nothing. What the
    /// drain does not cut is a program between one `receive` and the next —
    /// its `send` completes on its own clock, and this call is where it then
    /// learns the server is going away — so a program mid-step finishes the
    /// step and a program mid-wait ends at once.
    ///
    /// **A `receive` already parked when the drain begins is woken by it.**
    /// The first call registers a cut with the server's drain on the task the
    /// program runs on (`nvs_host::NvsStream::cut_at_drain`): a parked read
    /// ends on its deadline, on readiness or on a cancellation and on nothing
    /// else, and a plain wake would only send it back round its retry loop to
    /// park again. The cut turns that wake into a `WouldBlock` out of the
    /// read, which the codec returns untouched and the loop below reads the
    /// bit on. A drain that began before the first call needs no wake: the
    /// bit is read before the wait is armed.
    fn receive(&mut self) -> Result<Option<PeerFrame>, PeerError> {
        match self.receive_or(&|| false)? {
            Received::Frame(frame) => Ok(Some(frame)),
            Received::Closed | Received::Interrupted => Ok(None),
        }
    }

    /// [`Self::receive`], ended by an [`Self::interrupt`] that `pending`
    /// confirms. The interrupt raises the same flag the drain's cut does, so
    /// a `WouldBlock` out of the read is either one: the drain is read at the
    /// top of the loop, and `pending` here.
    fn receive_or(&mut self, pending: &dyn Fn() -> bool) -> Result<Received, PeerError> {
        if self.cut.is_none() {
            self.cut = self.socket.get_mut().cut_at_drain(self.draining.bit());
        }
        let idle_at = Instant::now() + self.bounds.idle;
        loop {
            if self.draining.is_draining() {
                self.close(Closing::ShuttingDown);
                return Ok(Received::Closed);
            }
            if self.expired() {
                return Ok(Received::Closed);
            }
            self.arm_until(idle_at);
            return match self.socket.read() {
                Ok(Message::Text(text)) => {
                    affords_copy(text.len())?;
                    Ok(Received::Frame(PeerFrame::Text(text.as_str().to_owned())))
                }
                Ok(Message::Binary(bytes)) => {
                    affords_copy(bytes.len())?;
                    Ok(Received::Frame(PeerFrame::Binary(bytes.to_vec())))
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => {
                    if self.idle_past(idle_at) {
                        return Ok(Received::Closed);
                    }
                    continue;
                }
                // `Frame` is a raw frame the codec only produces for a caller
                // that asked for one, which this is not.
                Ok(Message::Close(_) | Message::Frame(_)) => Ok(Received::Closed),
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    Ok(Received::Closed)
                }
                // A cut ended a parked read. A delivery is answered now, and a
                // drain is read at the top of the loop, the one place it is
                // acted on.
                Err(tungstenite::Error::Io(io)) if io.kind() == std::io::ErrorKind::WouldBlock => {
                    if pending() {
                        return Ok(Received::Interrupted);
                    }
                    if self.idle_past(idle_at) {
                        return Ok(Received::Closed);
                    }
                    continue;
                }
                Err(error) => match self.expiry(&error) {
                    Some(why) => {
                        self.close(why);
                        Ok(Received::Closed)
                    }
                    None => Err(failed(&error)),
                },
            };
        }
    }

    /// A cut on the descriptor's readable wait, fired by a publish
    /// (`nvs_stdlib::socket`'s `receive`).
    fn interrupt(&mut self) -> Option<nvs_runtime::Interrupt> {
        self.socket.get_mut().cut_once()
    }

    /// Sends one frame and flushes it, parking until the bytes are out.
    ///
    /// The *send timeout* of `rule:concurrency/a-connection-is-a-loop` is
    /// [`Connection::send`], armed here and reported as
    /// an error rather than as a close: this is the one operation whose failure
    /// a program must see, because a peer that stopped reading and a frame that
    /// went out are the same call otherwise.
    ///
    /// **A `send` begun at or past the drain deadline closes the connection
    /// with [`Closing::ShuttingDown`] and throws instead**
    /// (`rule:concurrency/a-drain-closes-a-connection-cleanly`): a program that
    /// only sends is reached by nothing else, and the period was what it was
    /// owed. One begun before the deadline is written whole however late it
    /// finishes.
    ///
    /// # A peer that stopped reading holds one frame, not every frame
    ///
    /// A send that fails leaves its frame in the codec's write buffer, which
    /// is outside every isolate's memory cap, and `tungstenite`'s own ceiling
    /// on that buffer is `usize::MAX`. So **the send after a failed one
    /// flushes that frame first, under the same window, and throws without
    /// queueing its own when the peer still is not reading.** A program that
    /// catches the error and keeps sending therefore costs one frame of buffer
    /// however long it goes on, where every frame it sent would otherwise wait
    /// there until the lifetime ended the connection. A frame is the bound
    /// rather than a byte ceiling on the codec's config, because the codec
    /// refuses any one message larger than that ceiling and the size of what a
    /// program sends is its own memory cap's to bound, not this module's. A
    /// peer that starts reading again gets the stalled frame and the next one
    /// in order, and a frame whose send threw is never written after it.
    ///
    /// # Errors
    ///
    /// The socket failed, or the send timeout expired — including the case
    /// where it was [`Connection::lifetime`] that expired first, since
    /// [`Framed::arm`] caps every wait by it and a connection past its lifetime
    /// may not keep writing — or an earlier send's frame still could not be
    /// written, or the server is past its drain deadline, or the connection is
    /// past its lifetime, which closes it with [`Closing::Expired`].
    fn send(&mut self, frame: PeerFrame) -> Result<(), PeerError> {
        if self.drain_deadline().is_some_and(|at| Instant::now() >= at) {
            self.close(Closing::ShuttingDown);
            return Err(PeerError::new(Closing::ShuttingDown.reason()));
        }
        if self.expired() {
            return Err(PeerError::new(Closing::Expired.reason()));
        }
        let message = match frame {
            PeerFrame::Text(text) => Message::Text(text.into()),
            PeerFrame::Binary(bytes) => Message::Binary(bytes.into()),
        };
        self.arm(self.bounds.send);
        if self.stalled {
            self.socket.flush().map_err(|error| failed(&error))?;
            self.stalled = false;
        }
        let sent = self.socket.send(message);
        self.stalled = sent.is_err();
        sent.map_err(|error| failed(&error))
    }

    /// The moment this connection first saw the drain plus
    /// [`Connection::drain`], taken on the first call that finds the drain
    /// begun and unchanged after that.
    fn drain_deadline(&mut self) -> Option<Instant> {
        if self.closing_at.is_none() && self.draining.is_draining() {
            self.closing_at = Some(Instant::now() + self.bounds.drain);
        }
        self.closing_at
    }

    /// A wake for the calling task on the server's drain — `nvs_host`'s, which
    /// is the one that can name the task.
    fn wake_at_drain(&mut self) -> Option<nvs_runtime::DrainWake> {
        nvs_host::wake_at_drain(self.draining.bit())
    }

    /// Starts RFC 6455's close handshake, ignoring what it fails with.
    ///
    /// A close that cannot be written is a connection that is already gone, and
    /// the descriptor closes with this object either way.
    ///
    /// The code and the reason are [`Closing`]'s, which is the one place this
    /// tree decides them — a peer told 1008 rather than 1000 is a client that
    /// can log why it will not simply reconnect into the same overflow.
    ///
    /// **The lifetime does not bound this write**, which is why the deadline is
    /// set here rather than through [`Framed::arm`]: the connection being over
    /// is the commonest reason to be closing one, and a close capped by an
    /// instant already in the past would send nothing at all — turning every
    /// [`Closing::Expired`] into the reset `rule:concurrency/connection-bounds-are-finite`
    /// asks this to replace. The send
    /// timeout still applies, so a peer that has stopped reading costs one
    /// window and not a stuck coroutine.
    fn close(&mut self, why: Closing) {
        self.socket
            .get_mut()
            .set_deadline(Instant::now() + self.bounds.send);
        drop(self.socket.close(Some(CloseFrame {
            code: CloseCode::from(why.code()),
            reason: why.reason().into(),
        })));
        drop(self.socket.flush());
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::time::Duration;

    use nvs_host::{NvsConnection, NvsTcp};
    use nvs_runtime::{Closing, PeerFrame, PeerSocket};

    use super::Framed;
    use crate::bounds::Connection;
    use crate::serve::Draining;

    /// A framed server half off any core, with an idle window that has passed
    /// by its first read, and the plain client half.
    fn framed_pair() -> (Framed, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = TcpStream::connect(addr).expect("the loopback refused a connection");
        let (server, _) = listener.accept().expect("the accept failed");
        let stream = NvsConnection::Tcp(
            NvsTcp::from_std(server).expect("the socket refused non-blocking mode"),
        );
        let bounds = Connection {
            idle: Duration::from_nanos(1),
            ..Connection::default()
        };
        (
            Framed::new(stream, Vec::new(), bounds, Draining::detached()),
            client,
        )
    }

    /// An open socket that waits holds one input buffer of [`super::READ_BUFFER`]
    /// and little more, before and after a message.
    #[test]
    fn an_open_socket_holds_one_small_input_buffer() {
        let before = nvs_runtime::budget::live_bytes();
        let (mut framed, mut client) = framed_bounded(1 << 20, 1 << 20);
        let held = || nvs_runtime::budget::live_bytes() - before;
        let most = isize::try_from(super::READ_BUFFER).expect("a small size") + 8 * 1024;
        assert!(held() < most, "{} bytes as it opens", held());

        client
            .write_all(&client_frame(0x81, b"hello"))
            .expect("the client's write");
        assert!(matches!(framed.receive(), Ok(Some(_))));
        assert!(held() < most, "{} bytes after a message", held());
    }

    /// [`framed_pair`] under small frame and message bounds and an idle
    /// window longer than any case here takes.
    fn framed_bounded(frame: usize, message: usize) -> (Framed, TcpStream) {
        framed_with(Connection {
            idle: Duration::from_secs(30),
            frame,
            message,
            ..Connection::default()
        })
    }

    /// A framed server half off any core under `bounds`, and the plain client
    /// half, whose reads end after ten seconds.
    fn framed_with(bounds: Connection) -> (Framed, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener had no address");
        let client = TcpStream::connect(addr).expect("the loopback refused a connection");
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("the socket refused a read timeout");
        let (server, _) = listener.accept().expect("the accept failed");
        let stream = NvsConnection::Tcp(
            NvsTcp::from_std(server).expect("the socket refused non-blocking mode"),
        );
        (
            Framed::new(stream, Vec::new(), bounds, Draining::detached()),
            client,
        )
    }

    /// A client frame carrying `payload`, masked with a zero key. `first` is
    /// the FIN bit and the opcode.
    fn client_frame(first: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![first];
        match u16::try_from(payload.len()) {
            Ok(short) if short < 126 => frame.push(0x80 | u8::try_from(short).expect("under 126")),
            Ok(medium) => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&medium.to_be_bytes());
            }
            Err(_) => {
                frame.push(0x80 | 127);
                let long = u64::try_from(payload.len()).expect("a length fits 64 bits");
                frame.extend_from_slice(&long.to_be_bytes());
            }
        }
        frame.extend_from_slice(&[0, 0, 0, 0]);
        frame.extend_from_slice(payload);
        frame
    }

    /// What the client reads once the server half is gone: the code and the
    /// reason of a close frame, or how the stream ended.
    fn what_the_client_reads_last(client: &mut TcpStream) -> String {
        let mut head = [0_u8; 2];
        if let Err(error) = client.read_exact(&mut head) {
            return format!("no close frame: {:?}", error.kind());
        }
        let mut body = vec![0_u8; usize::from(head[1] & 0x7F)];
        if let Err(error) = client.read_exact(&mut body) {
            return format!("a cut frame: {:?}", error.kind());
        }
        if head[0] & 0x0F != 0x8 || body.len() < 2 {
            return format!("a frame with opcode {:#x}", head[0] & 0x0F);
        }
        format!(
            "close {} {}",
            u16::from_be_bytes([body[0], body[1]]),
            String::from_utf8_lossy(&body[2..])
        )
    }

    /// The close a frame or message over its cap gets: `1009` and its reason.
    fn too_large() -> String {
        format!(
            "close {} {}",
            Closing::TooLarge.code(),
            Closing::TooLarge.reason()
        )
    }

    /// `[server.connection] max_frame`: a frame of exactly the bound is
    /// received, and a frame one byte over it is closed with `1009`, and
    /// `receive` returns `None`.
    #[test]
    fn an_inbound_frame_over_max_frame_closes_the_socket() {
        const FRAME: usize = 1024;
        let (mut framed, mut client) = framed_bounded(FRAME, 4 * FRAME);
        let mut frames = client_frame(0x81, &[b'a'; FRAME]);
        frames.extend_from_slice(&client_frame(0x81, &[b'b'; FRAME + 1]));
        client.write_all(&frames).expect("the write failed");

        match framed.receive() {
            Ok(Some(PeerFrame::Text(text))) => assert_eq!(text.len(), FRAME),
            other => panic!("a frame of exactly max_frame was not received: {other:?}"),
        }
        let over = framed.receive().map_err(|error| error.to_string());
        drop(framed);
        let last = what_the_client_reads_last(&mut client);
        assert_eq!(
            (format!("{over:?}"), last.as_str()),
            (String::from("Ok(None)"), too_large().as_str()),
            "a frame one byte over max_frame"
        );
    }

    /// `[server.connection] max_message`: fragments that add up to exactly
    /// the bound are one message, and one byte more is closed with `1009`.
    /// No fragment is over `max_frame`.
    #[test]
    fn a_fragmented_message_over_max_message_closes_the_socket() {
        const FRAME: usize = 1024;
        const MESSAGE: usize = 4 * FRAME;
        let (mut framed, mut client) = framed_bounded(FRAME, MESSAGE);
        let mut frames = client_frame(0x01, &[b'a'; FRAME]);
        frames.extend_from_slice(&client_frame(0x00, &[b'a'; FRAME]));
        frames.extend_from_slice(&client_frame(0x00, &[b'a'; FRAME]));
        frames.extend_from_slice(&client_frame(0x80, &[b'a'; FRAME]));
        frames.extend_from_slice(&client_frame(0x01, &[b'b'; FRAME]));
        for _ in 0..3 {
            frames.extend_from_slice(&client_frame(0x00, &[b'b'; FRAME]));
        }
        frames.extend_from_slice(&client_frame(0x80, b"b"));
        client.write_all(&frames).expect("the write failed");

        match framed.receive() {
            Ok(Some(PeerFrame::Text(text))) => assert_eq!(text.len(), MESSAGE),
            other => panic!("a message of exactly max_message was not received: {other:?}"),
        }
        let over = framed.receive().map_err(|error| error.to_string());
        drop(framed);
        let last = what_the_client_reads_last(&mut client);
        assert_eq!(
            (format!("{over:?}"), last.as_str()),
            (String::from("Ok(None)"), too_large().as_str()),
            "a message one byte over max_message"
        );
    }

    /// A client frame with an empty payload. `first` is the FIN bit and the
    /// opcode, and the frame is masked with a zero key, as a client's must be.
    fn empty_frame(first: u8) -> [u8; 6] {
        [first, 0x80, 0, 0, 0, 0]
    }

    /// The reason in the first close frame the server wrote, past the pongs
    /// before it. Every frame the server writes here is short and unmasked.
    fn close_reason(client: &mut TcpStream) -> String {
        loop {
            let mut head = [0_u8; 2];
            client
                .read_exact(&mut head)
                .expect("the server wrote no close frame");
            let mut body = vec![0_u8; usize::from(head[1] & 0x7F)];
            client
                .read_exact(&mut body)
                .expect("the server cut a frame short");
            if head[0] & 0x0F == 0x8 {
                return String::from_utf8_lossy(body.get(2..).unwrap_or_default()).into_owned();
            }
        }
    }

    /// Pings do not restart the idle window. The peer queues many pings and
    /// then a message, and `receive` closes on the idle window at the first
    /// ping. With the window restarted at each ping, the message would arrive.
    #[test]
    fn a_peer_that_sends_only_pings_is_closed_at_the_idle_timeout() {
        let (mut framed, mut client) = framed_pair();
        let mut frames = Vec::new();
        for _ in 0..1000 {
            frames.extend_from_slice(&empty_frame(0x89));
        }
        frames.extend_from_slice(&[0x81, 0x82, 0, 0, 0, 0, b'h', b'i']);
        client.write_all(&frames).expect("the write failed");

        assert_eq!(
            framed.receive().map_err(|error| error.to_string()),
            Ok(None)
        );
        assert_eq!(close_reason(&mut client), Closing::Idle.reason());
    }

    /// How many bytes a `receive` of `frame` held past `limit`, the most bytes
    /// it held, and whether it returned without an error.
    fn received_under(limit: usize, frame: &[u8]) -> (usize, usize, bool) {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_memory_limit(limit);
        let (mut framed, mut client) = framed_bounded(1 << 20, 1 << 20);
        let frame = frame.to_vec();
        let sending = std::thread::spawn(move || {
            client.write_all(&frame).expect("the write failed");
            client
        });
        let received = framed.receive().is_ok();
        let peak = ctx.memory_peak();
        drop(framed);
        drop(sending.join().expect("the client half panicked"));
        (peak.saturating_sub(limit), peak, received)
    }

    /// The codec has the whole message while it is copied, so the copy asks the
    /// memory limit first. The limit has room for the codec's own bytes here.
    #[test]
    fn a_received_message_stops_at_the_memory_limit_before_it_is_copied() {
        const MESSAGE: usize = 1 << 20;
        for opcode in [0x81, 0x82] {
            let frame = client_frame(opcode, &vec![b'a'; MESSAGE]);
            let (_, whole, received) = received_under(64 << 20, &frame);
            assert!(received, "the message fits in a large limit");
            let (past, _, received) = received_under(whole - MESSAGE / 2, &frame);
            assert_eq!((past, received), (0, false), "opcode {opcode:#x}");
        }
    }

    /// `[server.connection] max_lifetime`: a connection past its lifetime is
    /// closed by the next `receive`, also when a message already waits. The
    /// idle window has not passed, so the lifetime alone ends it.
    #[test]
    fn a_connection_past_its_lifetime_is_closed_with_a_message_waiting() {
        let (mut framed, mut client) = framed_with(Connection {
            idle: Duration::from_secs(30),
            lifetime: Duration::ZERO,
            ..Connection::default()
        });
        client
            .write_all(&client_frame(0x81, b"hi"))
            .expect("the write failed");

        assert_eq!(
            framed.receive().map_err(|error| error.to_string()),
            Ok(None)
        );
        assert_eq!(close_reason(&mut client), Closing::Expired.reason());
    }

    /// A message that never ends is closed on the idle window. The peer opens
    /// a text message and writes empty fragments after it for as long as the
    /// server reads, and the stream's streak check ends the read.
    #[test]
    fn a_peer_that_sends_only_empty_fragments_is_closed_at_the_idle_timeout() {
        let (mut framed, mut client) = framed_pair();
        let mut writer = client.try_clone().expect("the socket could not be cloned");
        let flood = std::thread::spawn(move || {
            let mut chunk = Vec::new();
            for _ in 0..10_000 {
                chunk.extend_from_slice(&empty_frame(0x00));
            }
            if writer.write_all(&empty_frame(0x01)).is_err() {
                return;
            }
            // About 4 MiB, more than sixteen of the codec's reads. The write
            // ends early once the server closes the socket.
            for _ in 0..70 {
                if writer.write_all(&chunk).is_err() {
                    return;
                }
            }
        });

        let received = framed.receive().map_err(|error| error.to_string());
        let reason = close_reason(&mut client);
        drop(framed);
        drop(client.shutdown(Shutdown::Both));
        flood.join().expect("the writing thread panicked");
        assert_eq!(received, Ok(None));
        assert_eq!(reason, Closing::Idle.reason());
    }
}
