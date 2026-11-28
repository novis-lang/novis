use nvs_ssh::{Config, Error, HostKeys, MAX_PACKET, MAX_PREAMBLE, Transport};

/// The SSH transport's reader of a server's version line and plaintext packets
/// must not panic on any bytes, and what it holds stays bounded.
///
/// The bytes go to a fresh client [`Transport`] twice: whole, and in pieces of
/// as many bytes as the first byte says. After every read it accepts, the bytes
/// it holds that are not yet a whole packet are fewer than one packet of
/// [`MAX_PACKET`] and its length, and before any line has ended it holds at
/// most [`MAX_PREAMBLE`]. What it writes back stays under one packet, so a
/// server cannot make a client send more than it reads. Once a read fails,
/// every later read fails with [`Error::Closed`]. Both feedings give the same
/// verdict, since a packet read in pieces is the same packet.
pub fn ssh_packet(data: &[u8]) {
    let whole = verdict(data, data.len().max(1));
    let chunk = usize::from(data.first().copied().unwrap_or(1)).max(1);
    let pieces = verdict(data, chunk);
    assert_eq!(whole, pieces, "the verdict depends on how the bytes arrive");
}

/// Feeds `data` in pieces of `chunk` bytes, checks the bounds after each, and
/// returns whether every piece was accepted.
fn verdict(data: &[u8], chunk: usize) -> bool {
    let mut client = Transport::client(Config::default(), HostKeys::default());
    let mut written = client.take_output().len();
    let mut line_ended = false;
    for piece in data.chunks(chunk) {
        if client.feed(piece).is_err() {
            assert_eq!(client.feed(b""), Err(Error::Closed));
            return false;
        }
        line_ended |= piece.contains(&b'\n');
        let held = client.buffered();
        assert!(held < 4 + MAX_PACKET, "the transport holds {held} bytes");
        assert!(
            line_ended || held <= MAX_PREAMBLE,
            "the transport holds {held} bytes before a version line"
        );
        written += client.take_output().len();
        assert!(written <= MAX_PACKET, "the client wrote {written} bytes");
        while client.next_event().is_some() {}
    }
    true
}
