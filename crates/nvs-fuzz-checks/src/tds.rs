use nvs_db::fuzz::{
    TdsCell, TdsClock, TdsDay, TdsPacket, TdsStatement, tds_cancelled, tds_framed, tds_login,
    tds_message, tds_packets, tds_plaintext_survives, tds_prelogin, tds_statement, tds_tokens,
    tds_tunnelled,
};
use nvs_db::tds::{EnvChange, ServerMessage, Token};

/// The length of a packet's header.
const HEADER: usize = 8;

/// The status bit of a message's last packet.
const LAST: u8 = 0x01;

/// The packet type of every answer.
const ANSWER: u8 = 0x04;

/// The shortest description of a column: the user type, the flags, the type and
/// the length of the name.
const SHORTEST_COLUMN: usize = 8;

/// The readers of a SQL Server's bytes must not panic on any bytes, and what
/// they give is no larger than the bytes allow.
///
/// The first byte chooses the exchange, and the rest is what the server sends:
///
/// - 0: packets, and the first message out of them.
/// - 1: the payload of one message, read as tokens.
/// - 2: the packets that answer a statement.
/// - 3: the payload that answers a statement. The check cuts it into packets.
/// - 4: the packets that answer a PRELOGIN.
/// - 5: the packets that answer a login.
/// - 6: packets with the records of a TLS handshake. One byte more is the length
///   of the handshake, and the connection's own bytes follow it.
/// - 7: the packets that answer the cancellation of a statement.
///
/// The result is the same for any cut of the bytes. Two errors count as the same
/// result, because their texts may name different lengths. A connection that
/// takes another statement has read its answer to the last packet. Otherwise one
/// request could read the answer of another. No byte that arrives in plaintext
/// is read as part of the encrypted session.
pub fn tds(data: &[u8]) {
    let Some((choice, rest)) = data.split_first() else {
        return;
    };
    match choice % 8 {
        0 => packets(rest),
        1 => tokens(rest),
        2 => statement(rest),
        3 => statement_in_packets(rest),
        4 => {
            same_for_any_cut(rest, tds_prelogin);
            for chunk in [usize::MAX, 1, 7] {
                assert!(
                    !tds_plaintext_survives(rest, chunk),
                    "plaintext is read as part of the encrypted session"
                );
            }
        }
        5 => {
            if let Some(login) = same_for_any_cut(rest, tds_login) {
                assert!((512..=32_767).contains(&login.packet_size), "{login:?}");
                assert!(login.program.len() * 2 <= rest.len() * 3, "{login:?}");
            }
        }
        6 => {
            if let Some((handshake, sent)) = rest.split_first() {
                let handshake = usize::from(*handshake);
                let read =
                    same_for_any_cut(sent, |sent, chunk| tds_tunnelled(sent, chunk, handshake));
                if let Some(read) = read {
                    assert!(read.len() <= sent.len());
                }
            }
        }
        _ => {
            if let Some(left) = same_for_any_cut(rest, tds_cancelled) {
                let (packets, _) = tds_packets(rest, usize::MAX);
                let last = packets[..packets.len() - left].last();
                assert!(
                    last.is_some_and(|last| last.status & LAST != 0),
                    "the cancellation ended inside a message"
                );
            }
        }
    }
}

/// What `read` gives for `sent` whole, after a check that small pieces give the
/// same.
fn same_for_any_cut<T: PartialEq + std::fmt::Debug>(
    sent: &[u8],
    read: impl Fn(&[u8], usize) -> Result<T, String>,
) -> Option<T> {
    let whole = read(sent, usize::MAX).ok();
    for chunk in [1, 7] {
        assert_eq!(
            read(sent, chunk).ok(),
            whole,
            "pieces of {chunk} change the result"
        );
    }
    whole
}

/// Reads `sent` as packets and as one message.
fn packets(sent: &[u8]) {
    let whole = tds_packets(sent, usize::MAX);
    for chunk in [1, 7] {
        assert_eq!(
            tds_packets(sent, chunk),
            whole,
            "pieces of {chunk} change the packets"
        );
    }

    let (packets, _) = whole;
    let mut at = 0;
    for packet in &packets {
        let body = at + HEADER;
        assert_eq!(packet.kind, sent[at]);
        assert_eq!(packet.status, sent[at + 1]);
        assert_eq!(packet.payload, sent[body..body + packet.payload.len()]);
        at = body + packet.payload.len();
    }

    let message = same_for_any_cut(sent, tds_message);
    assert_eq!(message, first_message(&packets));
}

/// The first message of `packets`, or `None` where it has no last packet or
/// packets of two types.
fn first_message(packets: &[TdsPacket]) -> Option<(u8, Vec<u8>)> {
    let last = packets
        .iter()
        .position(|packet| packet.status & LAST != 0)?;
    let message = &packets[..=last];
    let kind = message[0].kind;
    if message.iter().any(|packet| packet.kind != kind) {
        return None;
    }
    let payload = message
        .iter()
        .flat_map(|packet| packet.payload.iter().copied())
        .collect();
    Some((kind, payload))
}

/// Reads `payload` as the tokens of one message.
fn tokens(payload: &[u8]) {
    let read = tds_tokens(payload);
    let mut before = 0;
    for (token, after) in &read.tokens {
        assert!(*after > before, "{token:?} was read from no bytes");
        let from = after - before;
        // Two bytes of UTF-16 become at most three of UTF-8.
        let held = held_by(token);
        assert!(held * 2 <= from * 3, "{held} bytes out of {from}");
        if let Token::Columns(columns) = token {
            assert!(columns.len() * SHORTEST_COLUMN <= from);
        }
        before = *after;
    }
    assert!(before <= payload.len());
    if read.error.is_none() {
        assert_eq!(before, payload.len());
    }
    for returned in read.returned.iter().flatten() {
        valid(returned);
    }

    // The reader of rows tries a token again when more bytes have arrived. So a
    // token read from a part of the message must be the token of the whole.
    if let Some((_, end)) = read.tokens.last() {
        assert_eq!(tds_tokens(&payload[..*end]).tokens, read.tokens);
    }
}

/// How many bytes of the server's text and values `token` keeps.
fn held_by(token: &Token) -> usize {
    let message =
        |sent: &ServerMessage| sent.message.len() + sent.server.len() + sent.procedure.len();
    match token {
        Token::Error(sent) | Token::Info(sent) => message(sent),
        Token::LoginAck(ack) => ack.program.len(),
        Token::Env(
            EnvChange::Database { from, to }
            | EnvChange::Language { from, to }
            | EnvChange::Charset { from, to },
        ) => from.len() + to.len(),
        Token::Columns(columns) => columns.iter().map(|column| column.name.len()).sum(),
        Token::ReturnValue(returned) => {
            returned.name.len() + returned.value.as_ref().map_or(0, Vec::len)
        }
        Token::Env(_) | Token::ReturnStatus(_) | Token::Order | Token::Done(_) => 0,
    }
}

/// Reads `sent` as the packets that answer a statement.
fn statement(sent: &[u8]) {
    let whole = tds_statement(sent, usize::MAX);
    answered(&whole, sent.len());
    for chunk in [1, 7] {
        let cut = tds_statement(sent, chunk);
        assert_same(&cut, &whole, chunk);
        assert_eq!(cut.left, whole.left, "pieces of {chunk}");
    }

    if whole.idle {
        let (packets, _) = tds_packets(sent, usize::MAX);
        let read = &packets[..packets.len() - whole.left];
        assert!(read.iter().all(|packet| packet.kind == ANSWER));
        assert_eq!(
            read.iter().position(|packet| packet.status & LAST != 0),
            read.len().checked_sub(1),
            "the connection takes a statement and its last answer is not read to the end"
        );
        assert!(!read.is_empty());
    }
}

/// Reads `payload` as the answer to a statement, in packets of three sizes.
fn statement_in_packets(payload: &[u8]) {
    let whole = tds_statement(&tds_framed(payload, usize::MAX), usize::MAX);
    answered(&whole, payload.len());
    for size in [1, 7] {
        let cut = tds_statement(&tds_framed(payload, size), usize::MAX);
        assert_same(&cut, &whole, size);
    }
}

/// `cut` and `whole` are the same result for a statement. An error's text and
/// the packets left unread depend on the cut.
fn assert_same(cut: &TdsStatement, whole: &TdsStatement, size: usize) {
    assert_eq!(cut.columns, whole.columns, "pieces of {size}");
    assert_eq!(cut.rows, whole.rows, "pieces of {size}");
    assert_eq!(cut.affected, whole.affected, "pieces of {size}");
    assert_eq!(cut.returned, whole.returned, "pieces of {size}");
    assert_eq!(cut.descriptor, whole.descriptor, "pieces of {size}");
    assert_eq!(
        cut.error.is_some(),
        whole.error.is_some(),
        "pieces of {size}: {:?} and {:?}",
        cut.error,
        whole.error
    );
    assert_eq!(cut.idle, whole.idle, "pieces of {size}");
}

/// What holds for every statement whose answer has `sent` bytes.
fn answered(read: &TdsStatement, sent: usize) {
    assert!(read.columns.len() * SHORTEST_COLUMN <= sent);
    // The shortest row is the byte of its token.
    assert!(read.rows.len() <= sent);

    let mut held = 0;
    for row in &read.rows {
        assert_eq!(row.len(), read.columns.len());
        for cell in row.iter().flatten() {
            valid(cell);
            held += match cell {
                TdsCell::Text(text) => text.len(),
                TdsCell::Bytes(bytes) => bytes.len(),
                _ => 0,
            };
        }
    }
    assert!(held * 2 <= sent * 3, "{held} bytes out of {sent}");

    if read.error.is_none() {
        assert!(read.idle, "a whole answer leaves the connection busy");
        if !read.columns.is_empty() {
            assert_eq!(read.affected, Some(read.rows.len() as u64));
        }
    }
}

/// What holds for every value a column gives.
fn valid(cell: &TdsCell) {
    match cell {
        TdsCell::Date(day) => valid_day(*day),
        TdsCell::Time(clock) => valid_clock(*clock),
        TdsCell::DateTime(day, clock) | TdsCell::Instant(day, clock, _) => {
            valid_day(*day);
            valid_clock(*clock);
        }
        _ => {}
    }
}

/// The month and the day are in a calendar. The year is not checked, because
/// `Core\Time` refuses one it does not have.
fn valid_day((_, month, day): TdsDay) {
    assert!((1..=12).contains(&month), "month {month}");
    assert!((1..=31).contains(&day), "day {day}");
}

/// The time is one that a clock shows.
fn valid_clock((hour, minute, second, nanosecond): TdsClock) {
    assert!(hour < 24, "hour {hour}");
    assert!(minute < 60, "minute {minute}");
    assert!(second < 60, "second {second}");
    assert!(nanosecond < 1_000_000_000, "nanosecond {nanosecond}");
}
