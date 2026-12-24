//! The door to the readers of a SQL Server's bytes, which are private to
//! `crate::tds`. This module is that one's child, so it reads them without a
//! wider visibility.

use super::*;
use crate::fuzz::Sent;

/// A civil date: the year, the month and the day.
pub type TdsDay = (i32, u8, u8);

/// A time of day: the hour, the minute, the second and the nanosecond.
pub type TdsClock = (u8, u8, u8, u32);

/// One value of a column, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TdsCell {
    /// SQL `NULL`.
    Null,
    /// A `bit`.
    Bool(bool),
    /// An integer of any width.
    Int(i64),
    /// The bits of a float.
    Float(u64),
    /// The text of a decimal.
    Decimal(String),
    /// A text.
    Text(String),
    /// A binary value.
    Bytes(Vec<u8>),
    /// A date.
    Date(TdsDay),
    /// A time of day.
    Time(TdsClock),
    /// A date and a time without an offset.
    DateTime(TdsDay, TdsClock),
    /// A date and a time at an offset in seconds.
    Instant(TdsDay, TdsClock, i32),
    /// A UUID.
    Uuid([u8; 16]),
}

/// One packet as the reader took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TdsPacket {
    /// The byte of the packet's type.
    pub kind: u8,
    /// The byte of the packet's status bits.
    pub status: u8,
    /// The bytes after the header.
    pub payload: Vec<u8>,
}

/// The tokens of one message.
#[derive(Debug, PartialEq, Eq)]
pub struct TdsTokens {
    /// Each token, and how many bytes of the message were read after it.
    pub tokens: Vec<(Token, usize)>,
    /// The decoded value of each output parameter among the tokens, or the
    /// text of the decoder's error.
    pub returned: Vec<Result<TdsCell, String>>,
    /// The text of the error the message ended with.
    pub error: Option<String>,
}

/// What a statement gave, up to its end or its first error.
#[derive(Debug, PartialEq, Eq)]
pub struct TdsStatement {
    /// The columns of the result set.
    pub columns: Vec<TdsColumn>,
    /// The decoded values of each row, or the text of the decoder's error.
    pub rows: Vec<Vec<Result<TdsCell, String>>>,
    /// The count of affected rows.
    pub affected: Option<u64>,
    /// The last output parameter.
    pub returned: Option<ReturnValue>,
    /// The open transaction's descriptor, or 0.
    pub descriptor: u64,
    /// The text of the error the statement ended with.
    pub error: Option<String>,
    /// Whether the connection takes another statement.
    pub idle: bool,
    /// How many whole packets the statement left unread.
    pub left: usize,
}

/// What an accepted login gave.
#[derive(Debug, PartialEq, Eq)]
pub struct TdsLogin {
    /// The server's product name.
    pub program: String,
    /// The server's version.
    pub version: String,
    /// The packet size in force after the login.
    pub packet_size: u16,
}

/// A wire a server sent `sent` on, in pieces of at most `chunk` octets.
fn wire(sent: &[u8], chunk: usize) -> Wire<Sent<'_>> {
    Wire::new(Sent::over(sent, chunk))
}

/// The text of an error.
fn text_of(error: io::Error) -> String {
    error.to_string()
}

/// How many whole packets `wire` still gives.
fn unread(wire: &mut Wire<Sent<'_>>) -> usize {
    let mut left = 0;
    while wire.read_packet().is_ok() {
        left += 1;
    }
    left
}

/// The parts of `date`.
fn day_of(date: TdsDate) -> TdsDay {
    (date.year, date.month, date.day)
}

/// The parts of `time`.
fn clock_of(time: TdsTime) -> TdsClock {
    (time.hour, time.minute, time.second, time.nanosecond)
}

/// `value` decoded as `column` describes it.
fn cell(column: &TdsColumn, value: Option<&[u8]>) -> Result<TdsCell, String> {
    Ok(match scalar(column, value).map_err(text_of)? {
        TdsScalar::Null => TdsCell::Null,
        TdsScalar::Bool(value) => TdsCell::Bool(value),
        TdsScalar::Int(value) => TdsCell::Int(value),
        TdsScalar::Float(value) => TdsCell::Float(value.to_bits()),
        TdsScalar::Decimal(value) => TdsCell::Decimal(value.to_string()),
        TdsScalar::Text(text) => TdsCell::Text(text.into_owned()),
        TdsScalar::Bytes(octets) => TdsCell::Bytes(octets.to_vec()),
        TdsScalar::Date(date) => TdsCell::Date(day_of(date)),
        TdsScalar::Time(time) => TdsCell::Time(clock_of(time)),
        TdsScalar::DateTime { date, time } => TdsCell::DateTime(day_of(date), clock_of(time)),
        TdsScalar::Instant { date, time, offset } => {
            TdsCell::Instant(day_of(date), clock_of(time), offset)
        }
        TdsScalar::Uuid(octets) => TdsCell::Uuid(octets),
    })
}

/// Every packet of `sent`, up to the first one that is not whole or not valid,
/// and the kind of the error there.
#[must_use]
pub fn tds_packets(sent: &[u8], chunk: usize) -> (Vec<TdsPacket>, io::ErrorKind) {
    let mut wire = wire(sent, chunk);
    let mut packets = Vec::new();
    loop {
        match wire.read_packet() {
            Ok(packet) => packets.push(TdsPacket {
                kind: packet.kind.byte(),
                status: packet.status.bits(),
                payload: packet.payload,
            }),
            Err(e) => return (packets, e.kind()),
        }
    }
}

/// The type and the payload of the first message in `sent`.
///
/// # Errors
///
/// The text of the reader's error.
pub fn tds_message(sent: &[u8], chunk: usize) -> Result<(u8, Vec<u8>), String> {
    let message = wire(sent, chunk).read_message().map_err(text_of)?;
    Ok((message.kind.byte(), message.payload))
}

/// Every token of the message `payload`, up to the first error.
#[must_use]
pub fn tds_tokens(payload: &[u8]) -> TdsTokens {
    let mut reader = Tokens::over(payload);
    let mut read = TdsTokens {
        tokens: Vec::new(),
        returned: Vec::new(),
        error: None,
    };
    loop {
        match reader.next_token() {
            Ok(Some(token)) => {
                if let Token::ReturnValue(returned) = &token {
                    let column = TdsColumn {
                        name: returned.name.clone(),
                        user_type: 0,
                        flags: 0,
                        type_info: returned.type_info,
                    };
                    read.returned.push(cell(&column, returned.value.as_deref()));
                }
                read.tokens.push((token, reader.consumed()));
            }
            Ok(None) => return read,
            Err(e) => {
                read.error = Some(text_of(e));
                return read;
            }
        }
    }
}

/// `payload` as one answer to a statement, in packets of at most `size` bytes
/// of payload.
#[must_use]
pub fn tds_framed(payload: &[u8], size: usize) -> Vec<u8> {
    let most = usize::from(u16::MAX) - HEADER;
    let mut out = Vec::new();
    let mut rest = payload;
    loop {
        let (now, later) = rest.split_at(rest.len().min(size.clamp(1, most)));
        let status = if later.is_empty() {
            Status::EOM
        } else {
            Status::NORMAL
        };
        let length = u16::try_from(HEADER + now.len()).expect("a packet's length is a u16");
        out.extend_from_slice(&[PacketType::TabularResult.byte(), status.bits()]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&[0, 0, 1, 0]);
        out.extend_from_slice(now);
        if later.is_empty() {
            return out;
        }
        rest = later;
    }
}

/// What a statement gives whose request is already sent, for a server that
/// sends `sent` in pieces of at most `chunk` octets and then closes the
/// connection.
#[must_use]
pub fn tds_statement(sent: &[u8], chunk: usize) -> TdsStatement {
    let mut wire = wire(sent, chunk);
    let state = Cell::new(State::Executing);
    let mut read = TdsStatement {
        columns: Vec::new(),
        rows: Vec::new(),
        affected: None,
        returned: None,
        descriptor: 0,
        error: None,
        idle: false,
        left: 0,
    };
    let span = QuerySpan::opened(Driver::SqlServer, "select 1");
    match read_rows(&mut wire, &state, span) {
        Ok(mut answer) => {
            read.columns = answer.columns().to_vec();
            loop {
                match answer.next_row() {
                    Ok(Some(row)) => read.rows.push(cells(&read.columns, &row)),
                    Ok(None) => break,
                    Err(e) => {
                        read.error = Some(text_of(e));
                        break;
                    }
                }
            }
            read.affected = answer.affected();
            read.returned = answer.returned().cloned();
        }
        Err(e) => read.error = Some(text_of(e)),
    }
    read.descriptor = wire.descriptor();
    read.idle = state.get() == State::Idle;
    read.left = unread(&mut wire);
    read
}

/// Each value of `row`, decoded.
fn cells(columns: &[TdsColumn], row: &TdsRow) -> Vec<Result<TdsCell, String>> {
    (0..row.len())
        .map(|index| match (columns.get(index), row.column(index)) {
            (Some(column), Some(value)) => cell(column, value),
            _ => Err("a row has a value with no column".to_owned()),
        })
        .collect()
}

/// Reads `sent` as the answer to a PRELOGIN.
///
/// # Errors
///
/// The text of the reader's error.
pub fn tds_prelogin(sent: &[u8], chunk: usize) -> Result<(), String> {
    prelogin(&mut wire(sent, chunk)).map_err(text_of)
}

/// Whether a packet of `sent` is still read after the connection becomes
/// encrypted. All of `sent` is plaintext, so this must be `false`.
#[must_use]
pub fn tds_plaintext_survives(sent: &[u8], chunk: usize) -> bool {
    let mut plain = wire(sent, chunk);
    if prelogin(&mut plain).is_err() {
        return false;
    }
    // The encrypted session of a server that sends nothing in it.
    plain
        .upgrade(|_| Ok(Sent::over(&[], 1)))
        .is_ok_and(|mut session| session.read_packet().is_ok())
}

/// What the TLS session reads out of `sent`: `handshake` bytes out of packets,
/// and then the connection's own bytes to their end.
///
/// # Errors
///
/// The text of the reader's error.
pub fn tds_tunnelled(sent: &[u8], chunk: usize, handshake: usize) -> Result<Vec<u8>, String> {
    let mut tunnel = Tunnel::wrapping(Sent::over(sent, chunk));
    let end = tunnel.end();
    let mut out = Vec::new();
    let mut room = [0; 5];
    while out.len() < handshake {
        let most = room.len().min(handshake - out.len());
        let read = tunnel.read(&mut room[..most]).map_err(text_of)?;
        if read == 0 {
            break;
        }
        out.extend_from_slice(&room[..read]);
    }
    end.handshake_done();
    tunnel.read_to_end(&mut out).map_err(text_of)?;
    Ok(out)
}

/// Reads `sent` as the answer to a login.
///
/// # Errors
///
/// The text of the reader's error, or of the server's.
pub fn tds_login(sent: &[u8], chunk: usize) -> Result<TdsLogin, String> {
    let target = TdsTarget {
        host: "db.example.com",
        user: "app",
        password: "secret",
        database: "shop",
        tls: CallPolicy::default(),
        time_zone: 0,
        statement_cache: 0,
    };
    let mut wire = wire(sent, chunk);
    let ack = login(&mut wire, &target).map_err(text_of)?;
    Ok(TdsLogin {
        version: ack.server_version(),
        program: ack.program,
        packet_size: wire.framing().packet_size(),
    })
}

/// Cancels a running statement and reads to the server's confirmation. The
/// result is how many whole packets are left unread.
///
/// # Errors
///
/// The text of the reader's error.
pub fn tds_cancelled(sent: &[u8], chunk: usize) -> Result<usize, String> {
    let mut wire = wire(sent, chunk);
    wire.cancel().map_err(text_of)?;
    Ok(unread(&mut wire))
}
