//! [`Wire`] — one connection's framed stream, which is what every exchange in
//! this driver reads and writes instead of the socket.
//!
//! [`Wire::read_message`] concatenates packets until [`Status::EOM`] arrives and
//! is what a handshake uses; [`Wire::read_packet`] is what the row path uses,
//! because a result set is bounded by the table rather than by the protocol.
//! [`mod@super`]'s doc owns the choice between them.

use super::*;

/// A TDS conversation over one stream.
///
/// [`crate::mysql`]'s `Wire` and for its reasons: one place owns the framing
/// and the buffered remainder, so no caller can write half a packet, and the
/// default type parameter is the stream a real connection has while a test
/// substitutes anything that reads and writes.
///
/// That default carries a [`Tunnel`] where the other drivers' carry the socket
/// itself, and it is not decoration: the TLS handshake
/// (`rule:core-classes/db-safe-connection-defaults`) is *tunnelled* here,
/// so the `rustls` session a live connection ends up holding was handshaken
/// over the framing rather than over the socket. [`TdsConn::connect`] is where
/// that type is built, and [`negotiate_tls`] is what answers it.
pub struct Wire<S: Read + Write = NvsTls<Tunnel<NvsTcp>>> {
    stream: S,
    inbox: Vec<u8>,
    codec: Codec,
    /// `rule:core-classes/db-transactions`'s open transaction, as the descriptor every request has to
    /// name it by, and zero where none is open.
    ///
    /// **Here rather than beside [`crate::conn::TdsConn::depth`], for the
    /// reason the packet size is here**: it is a property of this session on
    /// this stream, written by an `ENVCHANGE` the server sent and read by the
    /// next request's `ALL_HEADERS`, and every function on either side of that
    /// already holds the wire. A `Cell` on the connection would be the same
    /// value threaded through every signature that has it in hand — and one of
    /// them, [`TdsRows`], reads its tokens with nothing but the wire borrowed.
    /// The depth stays on the connection because a transaction's *nesting* is
    /// this driver's own accounting; the descriptor is the server's.
    descriptor: u64,
    /// Whether the last failure was a read this end stopped — its deadline
    /// passed, or its task was cancelled — with every write whole.
    ///
    /// [`crate::mysql`]'s `Wire::stalled`, for its reason: only such a wire can
    /// be settled. A packet that arrived in part stays in the inbox, so a stop
    /// anywhere in a packet still leaves the framing in step. A failed write, a
    /// header that did not decode and a peer that closed each clear it, and so
    /// does every packet read or message sent whole.
    stalled: bool,
}

impl<S: Read + Write> std::fmt::Debug for Wire<S> {
    /// How much is buffered, and nothing about the stream: a `rustls` session
    /// holds key material, and a buffered packet is one request's data.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wire")
            .field("buffered", &self.inbox.len())
            .finish_non_exhaustive()
    }
}

impl<S: Read + Write> Wire<S> {
    /// A wire over a stream that is already connected, framing at
    /// [`DEFAULT_PACKET_SIZE`].
    pub fn new(stream: S) -> Wire<S> {
        Wire {
            stream,
            inbox: Vec::new(),
            codec: Codec::default(),
            descriptor: NO_TRANSACTION,
            stalled: false,
        }
    }

    /// The same conversation over an encrypted stream.
    ///
    /// `wrap` receives the plaintext stream and gives the encrypted one, which
    /// is built from this wire's own socket. The codec and the descriptor stay
    /// as they are.
    ///
    /// **The inbox must be empty.** Its bytes arrived in plaintext, and the
    /// first read after the upgrade would take them as bytes of the encrypted
    /// session. So anyone on the network path could forge the answer to the
    /// login or to a statement. A server sends nothing between its PRELOGIN
    /// answer and the client's first TLS record, so an honest one never meets
    /// this error.
    ///
    /// # Errors
    ///
    /// `InvalidData` for bytes that arrived before the upgrade and were not
    /// read, and whatever `wrap` reported.
    pub fn upgrade<T: Read + Write>(
        self,
        wrap: impl FnOnce(S) -> io::Result<T>,
    ) -> io::Result<Wire<T>> {
        if !self.inbox.is_empty() {
            return Err(malformed(format!(
                "the server sent {} byte(s) in plaintext after its PRELOGIN answer, where only \
                 the TLS handshake may follow",
                self.inbox.len()
            )));
        }
        Ok(Wire {
            stream: wrap(self.stream)?,
            inbox: Vec::new(),
            codec: self.codec,
            descriptor: self.descriptor,
            stalled: self.stalled,
        })
    }

    /// Bounds every wait on this wire by `at`, or lifts the bound.
    ///
    /// [`crate::pg`]'s `set_deadline` for `rule:core-classes/db-statement-members`'s statement deadline, and
    /// the one driver where the forwarding is two hops rather than one: this
    /// session sits on a [`Tunnel`](super::prelogin::Tunnel), which sits on the
    /// socket, and `nvs_host::net::Deadline` is what carries the instant down
    /// both of them.
    pub fn set_deadline(&mut self, at: Option<std::time::Instant>)
    where
        S: nvs_host::net::Deadline,
    {
        self.stream.set_deadline(at);
    }

    /// The open transaction's descriptor, for the `ALL_HEADERS` of the request
    /// about to go out — zero where no transaction is open.
    #[must_use]
    pub fn descriptor(&self) -> u64 {
        self.descriptor
    }

    /// What an [`EnvChange::Transaction`] said the open transaction now is.
    ///
    /// Written by whoever reads the token — [`TdsRows`] on a statement's
    /// answer, [`reset_session`] on the reset's — rather than by the code that
    /// sent the `BEGIN`: the descriptor is the server's answer and not a
    /// consequence of the command, and a `BEGIN` inside a batch this driver did
    /// not write would move it just the same.
    pub fn set_descriptor(&mut self, descriptor: u64) {
        self.descriptor = descriptor;
    }

    /// The framing, for the negotiation that resizes it.
    pub fn codec(&mut self) -> &mut Codec {
        &mut self.codec
    }

    /// The framing as it now stands.
    ///
    /// A [`Codec`] is `Copy` and holds one number, so this hands back the value
    /// rather than a borrow: a caller reading the packet size while it also
    /// holds the message it read is the ordinary case, and a shared borrow of
    /// the wire would make it the awkward one.
    #[must_use]
    pub fn framing(&self) -> Codec {
        self.codec
    }

    /// The stream underneath, for the tests that assert on what was written to
    /// it. There is no non-test reader: a driver talks through the methods
    /// below.
    #[cfg(test)]
    pub(super) fn peer(&self) -> &S {
        &self.stream
    }

    /// Frames `payload` as a whole message, writes all of it, and flushes.
    ///
    /// One function because a half-written message is the shape `rule:core-classes/db-connection-busy-state`
    /// calls poison, and `write_all` is the only spelling that cannot leave
    /// one. `status` is the extra bits of [`Codec::encode`]; the ordinary
    /// caller passes [`Status::NORMAL`].
    ///
    /// # Errors
    ///
    /// Whatever the stream reported.
    pub fn send(&mut self, kind: PacketType, status: Status, payload: &[u8]) -> io::Result<()> {
        let mut out = Vec::with_capacity(self.codec.framed_len(payload.len()));
        self.codec.encode(kind, status, payload, &mut out);
        self.stalled = false;
        self.stream.write_all(&out)?;
        self.stream.flush()
    }

    /// Whether the last failure on this wire was a read this end stopped,
    /// which is the one failure [`Wire::cancel`] can recover from.
    #[must_use]
    pub fn stalled(&self) -> bool {
        self.stalled
    }

    /// Sends an [`PacketType::Attention`] and reads to the server's
    /// acknowledgment of it —
    /// `rule:concurrency/a-deadline-bounds-the-cancel-not-the-return`.
    ///
    /// The attention goes over this same socket: TDS reads it while a request
    /// runs, so no second connection is needed. The server then ends the
    /// request and sends a `DONE` with [`DONE_ATTN`] as the last token of a
    /// message. What comes before it is the rest of the cancelled answer, and
    /// it is read and dropped a packet at a time. Only the last thirteen bytes
    /// of the stream are kept, because a `DONE` is that long and may be cut
    /// across two packets.
    ///
    /// The caller bounds the wait with [`Wire::set_deadline`].
    ///
    /// # Errors
    ///
    /// Whatever the write or [`Wire::read_packet`] reported.
    pub fn cancel(&mut self) -> io::Result<()> {
        const DONE_LEN: usize = 13;
        self.send(PacketType::Attention, Status::NORMAL, &[])?;
        let mut tail: Vec<u8> = Vec::with_capacity(DONE_LEN * 2);
        loop {
            let packet = self.read_packet()?;
            tail.extend_from_slice(&packet.payload);
            if tail.len() > DONE_LEN {
                tail.drain(..tail.len() - DONE_LEN);
            }
            if packet.status.contains(Status::EOM)
                && tail.len() == DONE_LEN
                && tail[0] == TOKEN_DONE
                && u16::from_le_bytes([tail[1], tail[2]]) & DONE_ATTN != 0
            {
                return Ok(());
            }
        }
    }

    /// Reads until the inbox holds a whole packet, and takes it.
    ///
    /// The primitive, and the one a result set is read with: bytes that arrived
    /// after this packet stay buffered for the next call. A driver reading a
    /// handshake message wants [`Wire::read_message`] instead — a TDS token is
    /// cut at whatever offset the packet size lands on, so a packet is not a
    /// unit anything above framing can parse on its own.
    ///
    /// # Errors
    ///
    /// `UnexpectedEof` when the peer closed mid-packet, `InvalidData` for a
    /// header [`decode`] refuses, and whatever the stream reported.
    pub fn read_packet(&mut self) -> io::Result<Packet> {
        loop {
            let decoded = decode(&self.inbox).inspect_err(|_| self.stalled = false)?;
            if let Some(framed) = decoded {
                let payload = self.inbox[framed.body].to_vec();
                self.inbox.drain(..framed.total);
                self.stalled = false;
                return Ok(Packet {
                    kind: framed.kind,
                    status: framed.status,
                    payload,
                });
            }

            let filled = fill(&mut self.stream, &mut self.inbox).inspect_err(|e| {
                self.stalled = matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::ConnectionAborted
                );
            })?;
            if filled == 0 {
                self.stalled = false;
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the server closed the connection part-way through a TDS packet",
                ));
            }
        }
    }

    /// Reads packets until one carries [`Status::EOM`], and answers their
    /// payloads concatenated.
    ///
    /// # Errors
    ///
    /// As [`Wire::read_packet`], plus `InvalidData` for a continuation packet
    /// whose type disagrees with the message's — which is the stream out of
    /// sync rather than a message worth parsing — and for a message past
    /// [`MAX_MESSAGE`]. `OutOfMemory` for one the request cannot afford.
    pub fn read_message(&mut self) -> io::Result<Message> {
        let first = self.read_packet()?;
        let kind = first.kind;
        let mut status = first.status;
        let mut payload = first.payload;

        while !status.contains(Status::EOM) {
            let next = self.read_packet()?;
            if next.kind != kind {
                return Err(malformed(format!(
                    "a TDS message of type 0x{:02X} continued with a packet of type 0x{:02X}",
                    kind.byte(),
                    next.kind.byte()
                )));
            }
            if payload.len() + next.payload.len() > MAX_MESSAGE {
                return Err(malformed(format!(
                    "a TDS message grew past this driver's {MAX_MESSAGE}-byte ceiling"
                )));
            }
            afford_answer_growth(payload.len(), payload.capacity(), next.payload.len(), 1)?;
            payload.extend_from_slice(&next.payload);
            status = next.status;
        }

        Ok(Message { kind, payload })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tds::testing::*;

    #[test]
    fn what_send_writes_is_what_the_codec_framed() {
        let mut wire = Wire::new(Script::silent());
        wire.send(PacketType::PreLogin, Status::NORMAL, b"abc")
            .expect("the script accepts every write");

        let mut expected = Vec::new();
        Codec::default().encode(PacketType::PreLogin, Status::NORMAL, b"abc", &mut expected);
        assert_eq!(wire.peer().sent, expected);
    }

    /// A stream that answers each read with the next chunk, and `TimedOut`
    /// for a `None`, as a socket whose deadline passed does.
    struct Stalling {
        chunks: std::collections::VecDeque<Option<Vec<u8>>>,
        sent: Vec<u8>,
    }

    impl Read for Stalling {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.chunks.pop_front() {
                None => Ok(0),
                Some(None) => Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the deadline passed",
                )),
                Some(Some(chunk)) => {
                    buf[..chunk.len()].copy_from_slice(&chunk);
                    Ok(chunk.len())
                }
            }
        }
    }

    impl Write for Stalling {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// `TdsConn::settle`'s precondition and its drain: a read the deadline
    /// stopped part-way through a packet leaves the wire stalled, and
    /// `cancel` sends an attention and reads past the rest of the answer to
    /// the `DONE` with the attention bit, even when that `DONE` is cut across
    /// two packets.
    #[test]
    fn a_stalled_read_is_cancelled_and_drained_to_the_attention_acknowledgment() {
        let answer = packet(
            PacketType::TabularResult,
            Status::EOM,
            1,
            &done_token(DONE_COUNT, 0),
        );
        let (head, rest) = answer.split_at(5);
        let ack = done_token(DONE_ATTN, 0);
        let mut tail = rest.to_vec();
        tail.extend(packet(
            PacketType::TabularResult,
            Status::NORMAL,
            1,
            &ack[..4],
        ));
        tail.extend(packet(PacketType::TabularResult, Status::EOM, 2, &ack[4..]));
        let mut wire = Wire::new(Stalling {
            chunks: [Some(head.to_vec()), None, Some(tail)].into(),
            sent: Vec::new(),
        });

        let stopped = wire
            .read_packet()
            .expect_err("a read the deadline stopped answered a packet");
        assert_eq!(stopped.kind(), io::ErrorKind::TimedOut);
        assert!(
            wire.stalled(),
            "a read the deadline stopped leaves the wire stalled"
        );

        wire.cancel()
            .expect("the rest of the answer and the acknowledgment arrived");
        assert!(!wire.stalled());
        assert!(wire.inbox.is_empty(), "the drain stopped short of the ack");
        let mut attention = Vec::new();
        Codec::default().encode(PacketType::Attention, Status::NORMAL, &[], &mut attention);
        assert_eq!(wire.stream.sent, attention);
    }

    /// A peer that closed leaves no boundary, so its wire is not stalled.
    #[test]
    fn a_closed_peer_does_not_stall_the_wire() {
        let mut wire = Wire::new(Stalling {
            chunks: [None].into(),
            sent: Vec::new(),
        });
        drop(wire.read_packet());
        assert!(wire.stalled());
        drop(wire.read_packet());
        assert!(!wire.stalled(), "a peer that closed leaves no boundary");
    }
}
