//! The door to the readers of a MySQL or MariaDB server's replies, which are
//! private to `crate::mysql`. This module is that one's child, so it reads them
//! without a wider visibility.
//!
//! No result has the text of an error, so one server's bytes give equal results
//! for every cut of them.

use std::cell::Cell;
use std::io::{self, Read, Write};

use mysql_common::constants::CapabilityFlags;
use mysql_common::io::ParseBuf;
use mysql_common::packets::{AuthPlugin, Column};
use mysql_common::proto::MyDeserialize;

use super::{
    Backend, CLIENT_CAPABILITIES, Login, MAX_AUTH_PACKETS, MYSQL, MySqlCell, MySqlDate, MySqlRow,
    MySqlScalar, MySqlTime, Owed, REQUIRED_CAPABILITIES, REQUIRED_OVER_A_SOCKET, Wire,
    authenticate, column_type, decode_row, drain_to_boundary, execute_many, label, login_roles,
    plugin_or_refuse, read_greeting, read_set, request_tls, scalar, start_statement,
};
use crate::conn::{Driver, ServerError, State};
use crate::fuzz::Sent;
use crate::maria::{MARIADB, plugin_or_refuse as maria_plugin_or_refuse};
use crate::span::QuerySpan;
use crate::sql::StatementCache;

/// The password every login uses. It is long enough that no hash has it by
/// chance.
const PASSWORD: &str = "correct-horse-battery-staple";

/// The most packets one login sends: the handshake response, and one packet for
/// each packet of the server's.
pub const MYSQL_MAX_LOGIN_PACKETS: usize = 1 + MAX_AUTH_PACKETS;

/// The server at the other end: the bytes it sends, how many of them were read,
/// and what it was sent.
struct Server<'a> {
    sent: Sent<'a>,
    read: usize,
    written: Vec<u8>,
    flushes: usize,
}

impl Read for Server<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let read = self.sent.read(out)?;
        self.read += read;
        Ok(read)
    }
}

impl Write for Server<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

/// A connection to a server that sends `sent` in pieces of at most `chunk`
/// octets.
fn wire_to<'a>(backend: &'static Backend, sent: &'a [u8], chunk: usize) -> Wire<Server<'a>> {
    Wire::on(
        backend,
        Server {
            sent: Sent::over(sent, chunk),
            read: 0,
            written: Vec::new(),
            flushes: 0,
        },
    )
}

/// How many of the server's bytes the readers took. The bytes that are only
/// buffered are not among them.
fn taken(wire: &Wire<Server<'_>>) -> usize {
    wire.stream.read - wire.inbox.len()
}

/// [`taken`] on a connection in [`State::Idle`], and `None` in every other
/// state.
fn taken_when_idle(wire: &Wire<Server<'_>>, state: &Cell<State>) -> Option<usize> {
    (state.get() == State::Idle).then(|| taken(wire))
}

/// What a login gave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MySqlLogin {
    /// The server's version text and connection id, where the greeting was
    /// accepted.
    pub greeting: Option<(String, u32)>,
    /// How many bytes were read, where the server accepted the login.
    pub open: Option<usize>,
    /// How many packets the client sent.
    pub packets: usize,
    /// Whether the client sent the password itself.
    pub password_sent: bool,
}

/// Reads `sent` as a greeting and the answers to a login, on a transport that
/// never leaves the machine. `maria` chooses the MariaDB driver.
#[must_use]
pub fn mysql_login(sent: &[u8], chunk: usize, maria: bool) -> MySqlLogin {
    let mut wire = wire_to(if maria { &MARIADB } else { &MYSQL }, sent, chunk);
    let roster: fn(&[u8]) -> io::Result<AuthPlugin<'static>> = if maria {
        maria_plugin_or_refuse
    } else {
        plugin_or_refuse
    };
    let mut login = MySqlLogin::default();
    if let Ok(mut greeting) = read_greeting(&mut wire, REQUIRED_OVER_A_SOCKET) {
        greeting.capabilities = greeting
            .capabilities
            .difference(CapabilityFlags::CLIENT_SSL);
        login.greeting = Some((greeting.banner.clone(), greeting.connection_id));
        let who = Login {
            user: "novis",
            password: PASSWORD,
            database: "shop",
            roster,
        };
        if authenticate(&mut wire, &who, &greeting).is_ok() {
            login.open = Some(taken(&wire));
        }
    }
    login.packets = wire.stream.flushes;
    login.password_sent = wire
        .stream
        .written
        .windows(PASSWORD.len())
        .any(|window| window == PASSWORD.as_bytes());
    login
}

/// How many bytes that arrived before the encryption are still buffered once
/// the client asked for it. `None` where the client closes the connection.
#[must_use]
pub fn mysql_upgrade(sent: &[u8], chunk: usize) -> Option<usize> {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    let greeting = read_greeting(&mut wire, REQUIRED_CAPABILITIES).ok()?;
    request_tls(&mut wire, &greeting).ok()?;
    Some(wire.inbox.len())
}

/// What a value of a column is, with a float as its bits so that two results
/// compare equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MySqlFuzzValue {
    /// SQL `NULL`.
    Null,
    /// A `BIT(1)`.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer.
    UInt(u64),
    /// The bits of a float.
    Float(u64),
    /// A decimal, as text.
    Decimal(String),
    /// A text.
    Text(String),
    /// Octets.
    Bytes(Vec<u8>),
    /// A date: year, month, day.
    Date(i32, u8, u8),
    /// A time: hour, minute, second, nanosecond.
    Time(u8, u8, u8, u32),
    /// A date and a time.
    DateTime(Box<MySqlFuzzValue>, Box<MySqlFuzzValue>),
}

/// One row, and where its cells are in its packet.
#[derive(Debug, PartialEq, Eq)]
pub struct MySqlFuzzRow {
    /// The length of the row's packet.
    pub packet: usize,
    /// How many cells the row has.
    pub cells: usize,
    /// The start and the end of each length-encoded cell in the packet.
    pub spans: Vec<(usize, usize)>,
    /// Each column's value, and `None` where the value was refused.
    pub values: Vec<Option<MySqlFuzzValue>>,
}

/// `date` as plain data.
fn date_of(date: MySqlDate) -> MySqlFuzzValue {
    MySqlFuzzValue::Date(date.year, date.month, date.day)
}

/// `time` as plain data.
fn time_of(time: MySqlTime) -> MySqlFuzzValue {
    MySqlFuzzValue::Time(time.hour, time.minute, time.second, time.nanosecond)
}

/// `value` as plain data.
fn value_of(value: MySqlScalar<'_>) -> MySqlFuzzValue {
    match value {
        MySqlScalar::Null => MySqlFuzzValue::Null,
        MySqlScalar::Bool(value) => MySqlFuzzValue::Bool(value),
        MySqlScalar::Int(value) => MySqlFuzzValue::Int(value),
        MySqlScalar::UInt(value) => MySqlFuzzValue::UInt(value),
        MySqlScalar::Float(value) => MySqlFuzzValue::Float(value.to_bits()),
        MySqlScalar::Decimal(value) => MySqlFuzzValue::Decimal(value.to_string()),
        MySqlScalar::Text(text) => MySqlFuzzValue::Text(text.to_owned()),
        MySqlScalar::Bytes(octets) => MySqlFuzzValue::Bytes(octets.to_vec()),
        MySqlScalar::Date(date) => date_of(date),
        MySqlScalar::Time(time) => time_of(time),
        MySqlScalar::DateTime { date, time } => {
            MySqlFuzzValue::DateTime(Box::new(date_of(date)), Box::new(time_of(time)))
        }
    }
}

/// `row` as plain data, each cell read as its column of `columns`.
fn row_of(columns: &[Column], row: &MySqlRow) -> MySqlFuzzRow {
    let spans = row.cells.iter().filter_map(|cell| match cell {
        MySqlCell::Bytes(span) => Some((span.start, span.end)),
        _ => None,
    });
    let values = columns.iter().enumerate().map(|(index, column)| {
        let cell = row.value(index)?;
        scalar(column, cell).ok().map(value_of)
    });
    MySqlFuzzRow {
        packet: row.packet.len(),
        cells: row.len(),
        spans: spans.collect(),
        values: values.collect(),
    }
}

/// What a prepared statement gave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MySqlStatement {
    /// Each column's label, and `None` where it is not UTF-8. Beside it is the
    /// name of the column's type.
    pub columns: Vec<(Option<String>, String)>,
    /// The rows that were read.
    pub rows: Vec<MySqlFuzzRow>,
    /// Whether the result was read to its end without an error.
    pub complete: bool,
    /// The affected count, once the result ended.
    pub affected: Option<u64>,
    /// The generated key, where there is one.
    pub last_id: Option<u64>,
    /// How many bytes were read, where the connection may be used again.
    pub idle: Option<usize>,
}

/// Reads `sent` as the answers to a prepare and an execute of a statement
/// without parameters, and reads every row.
#[must_use]
pub fn mysql_statement(sent: &[u8], chunk: usize) -> MySqlStatement {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    let state = Cell::new(State::Idle);
    let mut read = MySqlStatement::default();
    if let Ok(mut rows) = start_statement(
        &mut wire,
        &state,
        CLIENT_CAPABILITIES,
        &mut StatementCache::new(1),
        "SELECT 1",
        &[],
    ) {
        read.columns = rows
            .columns()
            .iter()
            .map(|column| {
                (
                    label(column).ok().map(str::to_owned),
                    format!("{:?}", column_type(column)),
                )
            })
            .collect();
        loop {
            match rows.next_row() {
                Ok(Some(row)) => read.rows.push(row_of(rows.columns(), &row)),
                Ok(None) => {
                    read.complete = true;
                    break;
                }
                Err(_) => break,
            }
        }
        read.affected = rows.affected();
        read.last_id = rows.last_id();
    }
    read.idle = taken_when_idle(&wire, &state);
    read
}

/// How many bytes are read from the server of [`mysql_statement`] where the
/// caller drops the result before its first row. `None` where the connection
/// may not be used again.
#[must_use]
pub fn mysql_statement_dropped(sent: &[u8], chunk: usize) -> Option<usize> {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    let state = Cell::new(State::Idle);
    drop(start_statement(
        &mut wire,
        &state,
        CLIENT_CAPABILITIES,
        &mut StatementCache::new(1),
        "SELECT 1",
        &[],
    ));
    taken_when_idle(&wire, &state)
}

/// What a batch gave.
#[derive(Debug, PartialEq, Eq)]
pub struct MySqlBatch {
    /// The sum of the counts, and `None` where the batch failed.
    pub affected: Option<u64>,
    /// How many bytes were read, where the connection may be used again.
    pub idle: Option<usize>,
}

/// Reads `sent` as the answers to a prepare and three executes, each with one
/// parameter.
#[must_use]
pub fn mysql_batch(sent: &[u8], chunk: usize) -> MySqlBatch {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    let state = Cell::new(State::Idle);
    let (one, three) = (b"1".as_slice(), b"three".as_slice());
    let sets: [&[Option<&[u8]>]; 3] = [&[Some(one)], &[None], &[Some(three)]];
    let affected = execute_many(
        &mut wire,
        &state,
        CLIENT_CAPABILITIES,
        &mut StatementCache::new(1),
        "INSERT INTO t VALUES (?)",
        &sets,
    )
    .ok();
    MySqlBatch {
        affected,
        idle: taken_when_idle(&wire, &state),
    }
}

/// The five bytes that describe a column to [`mysql_row`]: the type code, the
/// flags in little-endian order, the character set and the length.
pub type MySqlColumnBytes = [u8; 5];

/// Reads `packet` as one row of the columns `described`. `None` where a type
/// code is unknown or the packet is not such a row.
#[must_use]
pub fn mysql_row(described: &[MySqlColumnBytes], packet: &[u8]) -> Option<MySqlFuzzRow> {
    let mut columns = Vec::with_capacity(described.len());
    for &[code, low, high, charset, length] in described {
        // Catalog, schema, table, original table, name and original name.
        let mut definition = b"\x03def\0\0\0\x01c\0".to_vec();
        definition.extend_from_slice(&[0x0C, charset, 0, length, 0, 0, 0, code, low, high]);
        // The decimals and the filler.
        definition.extend_from_slice(&[0, 0, 0]);
        columns.push(Column::deserialize((), &mut ParseBuf(&definition)).ok()?);
    }
    let row = decode_row(&columns, packet.to_vec()).ok()?;
    Some(row_of(&columns, &row))
}

/// Reads `sent` as the answer to the question for the login's roles, and gives
/// the statement that sets them again and how many bytes were read. `None`
/// where the answer was refused.
#[must_use]
pub fn mysql_roles(sent: &[u8], chunk: usize, maria: bool) -> Option<(String, usize)> {
    let mut wire = wire_to(if maria { &MARIADB } else { &MYSQL }, sent, chunk);
    let statement = login_roles(&mut wire, CLIENT_CAPABILITIES).ok()?;
    Some((statement, taken(&wire)))
}

/// Reads `sent` as what a server still sends after a statement was stopped, and
/// gives how many bytes were read. `rows` says that the columns were read
/// before. `None` where the connection has to be closed.
#[must_use]
pub fn mysql_settled(sent: &[u8], chunk: usize, rows: bool) -> Option<usize> {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    wire.next_answer();
    wire.owed = if rows { Owed::Rows } else { Owed::Answer };
    drain_to_boundary(&mut wire, CLIENT_CAPABILITIES).ok()?;
    Some(taken(&wire))
}

/// Reads `sent` as the answer to one execute of a batch, and gives how many
/// bytes were read. `None` where the connection has to be closed.
#[must_use]
pub fn mysql_answer(sent: &[u8], chunk: usize) -> Option<usize> {
    let mut wire = wire_to(&MYSQL, sent, chunk);
    wire.next_answer();
    let mut span = QuerySpan::opened(Driver::MySql, "SELECT 1");
    match read_set(&mut wire, CLIENT_CAPABILITIES, &mut span) {
        Ok(_) => Some(taken(&wire)),
        Err(e) => ServerError::of(&e).is_some().then(|| taken(&wire)),
    }
}
