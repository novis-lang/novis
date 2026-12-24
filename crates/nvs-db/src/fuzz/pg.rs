//! The door to the readers of a PostgreSQL server's replies, which are private
//! to `crate::pg`. This module is that one's child, so it reads them without a
//! wider visibility.

use std::cell::Cell;
use std::io::{self, Read, Write};

use super::{
    PgColumn, PgDate, PgRows, PgScalar, PgTarget, PgTime, Wire, authenticate, execute_many,
    request_tls, reset_session, start_statement,
};
use crate::conn::State;
use crate::fuzz::Sent;
use crate::sql::StatementCache;

/// What a server's bytes say where the client's own nonce belongs. It has a
/// nonce's length, so replacing it moves no other byte.
pub const PG_NONCE: &[u8; 24] = b"{the client's own nonce}";

/// What a value of a column is, with a float as its bits so that two results
/// compare equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PgValue {
    /// SQL `NULL`.
    Null,
    /// A `boolean`.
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
    /// The octets of a `bytea`.
    Bytes(Vec<u8>),
    /// A date: year, month, day.
    Date(i32, u8, u8),
    /// A time: hour, minute, second, nanosecond.
    Time(u8, u8, u8, u32),
    /// A date, a time, and the offset from UTC in seconds where it has one.
    Moment(Box<PgValue>, Box<PgValue>, Option<i32>),
    /// A UUID.
    Uuid([u8; 16]),
    /// An array.
    Array(Vec<PgValue>),
}

/// A statement's result.
#[derive(Debug, PartialEq, Eq)]
pub struct PgReply {
    /// Each column's name, type OID and type modifier.
    pub columns: Vec<(String, u32, i32)>,
    /// Each row's columns, `None` where the value was refused.
    pub rows: Vec<Vec<Option<PgValue>>>,
    /// How many rows the statement changed.
    pub affected: Option<u64>,
    /// The key the last row returned.
    pub last_id: Option<u64>,
}

/// What an exchange gave, and whether the connection may be used again.
#[derive(Debug, PartialEq, Eq)]
pub struct PgOutcome<T> {
    /// The result, or the text of the reader's error.
    pub result: Result<T, String>,
    /// Whether the connection is at a message boundary.
    pub idle: bool,
}

fn date(date: PgDate) -> PgValue {
    PgValue::Date(date.year, date.month, date.day)
}

fn time(time: PgTime) -> PgValue {
    PgValue::Time(time.hour, time.minute, time.second, time.nanosecond)
}

fn plain(scalar: PgScalar<'_>) -> PgValue {
    match scalar {
        PgScalar::Null => PgValue::Null,
        PgScalar::Bool(value) => PgValue::Bool(value),
        PgScalar::Int(value) => PgValue::Int(value),
        PgScalar::UInt(value) => PgValue::UInt(value),
        PgScalar::Float(value) => PgValue::Float(value.to_bits()),
        PgScalar::Decimal(value) => PgValue::Decimal(value.to_string()),
        PgScalar::Text(value) => PgValue::Text(value.into_owned()),
        PgScalar::Bytes(value) => PgValue::Bytes(value.as_bytes().to_vec()),
        PgScalar::Date(value) => date(value),
        PgScalar::Time(value) => time(value),
        PgScalar::Timestamp {
            date: day,
            time: at,
        } => PgValue::Moment(Box::new(date(day)), Box::new(time(at)), None),
        PgScalar::Instant {
            date: day,
            time: at,
            offset,
        } => PgValue::Moment(Box::new(date(day)), Box::new(time(at)), Some(offset)),
        PgScalar::Uuid(value) => PgValue::Uuid(value),
        PgScalar::Array(items) => PgValue::Array(items.into_iter().map(plain).collect()),
    }
}

/// The value of a column with this type OID and modifier whose text is `body`,
/// or `None` where it is refused.
#[must_use]
pub fn pg_value(type_oid: u32, type_modifier: i32, body: &[u8]) -> Option<PgValue> {
    let column = PgColumn {
        name: "c".to_owned(),
        type_oid,
        type_modifier,
    };
    column.scalar(Some(body)).ok().map(plain)
}

/// Runs `exchange` against a server that sends `sent` in pieces of at most
/// `chunk` octets and then closes the connection.
fn outcome<T>(
    sent: &[u8],
    chunk: usize,
    exchange: impl FnOnce(&mut Wire<Sent<'_>>, &Cell<State>, &mut StatementCache) -> io::Result<T>,
) -> PgOutcome<T> {
    let mut wire = Wire::new(Sent::over(sent, chunk));
    let state = Cell::new(State::Idle);
    let mut cache = StatementCache::new(4);
    let result = exchange(&mut wire, &state, &mut cache).map_err(|why| why.to_string());
    PgOutcome {
        result,
        idle: state.get() == State::Idle,
    }
}

fn read_all(rows: &mut PgRows<'_, Sent<'_>>) -> io::Result<PgReply> {
    let columns = rows.columns().to_vec();
    let mut read = Vec::new();
    while let Some(row) = rows.next_row()? {
        let mut values = Vec::new();
        for (index, column) in columns.iter().enumerate() {
            // The first column the row does not have ends it.
            let Ok(body) = row.column(index) else {
                values.push(None);
                break;
            };
            values.push(column.scalar(body).ok().map(plain));
        }
        read.push(values);
    }
    Ok(PgReply {
        columns: columns
            .into_iter()
            .map(|column| (column.name, column.type_oid, column.type_modifier))
            .collect(),
        rows: read,
        affected: rows.affected(),
        last_id: rows.last_id(),
    })
}

/// What one statement gives for a server that sends `sent`.
#[must_use]
pub fn pg_statement(sent: &[u8], chunk: usize) -> PgOutcome<PgReply> {
    outcome(sent, chunk, |wire, state, cache| {
        read_all(&mut start_statement(wire, state, cache, "select 1", &[])?)
    })
}

/// How many rows a batch of `sets` executions changed, for a server that sends
/// `sent`.
#[must_use]
pub fn pg_batch(sent: &[u8], chunk: usize, sets: usize) -> PgOutcome<u64> {
    outcome(sent, chunk, |wire, state, cache| {
        let one: &[Option<&[u8]>] = &[Some(b"1")];
        execute_many(
            wire,
            state,
            cache,
            "insert into t values ($1)",
            &vec![one; sets],
        )
    })
}

/// What a reset between two requests gives for a server that sends `sent`.
#[must_use]
pub fn pg_reset(sent: &[u8], chunk: usize) -> PgOutcome<()> {
    outcome(sent, chunk, |wire, state, cache| {
        reset_session(wire, state, cache)
    })
}

/// Whether the server's answer to the request for TLS is a yes.
///
/// # Errors
///
/// The text of the reader's error.
pub fn pg_offers_tls(sent: &[u8], loopback: bool) -> Result<bool, String> {
    request_tls(&mut Sent::over(sent, 1), loopback).map_err(|why| why.to_string())
}

/// A server whose bytes are written before the login they answer. Each
/// [`PG_NONCE`] in them becomes the nonce the client sent. A client that reads
/// one before it has sent a nonce finds the connection closed.
struct Login {
    rest: Vec<u8>,
    chunk: usize,
    nonce: Option<[u8; 24]>,
}

impl Read for Login {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let marker = self
            .rest
            .windows(PG_NONCE.len())
            .position(|window| window == PG_NONCE);
        let mut ready = self.rest.len();
        if let Some(at) = marker {
            match self.nonce {
                Some(nonce) => self.rest[at..at + nonce.len()].copy_from_slice(&nonce),
                None => ready = at,
            }
        }
        // A marker after the first one is replaced by the read that reaches it.
        if let (Some(at), Some(_)) = (marker, self.nonce) {
            ready = at + PG_NONCE.len();
        }
        let take = self.chunk.min(ready).min(out.len());
        out[..take].copy_from_slice(&self.rest[..take]);
        self.rest.drain(..take);
        Ok(take)
    }
}

impl Write for Login {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The client's first message ends with its nonce.
        const BEFORE: &[u8] = b"n,,n=,r=";
        if let Some(at) = bytes
            .windows(BEFORE.len())
            .position(|found| found == BEFORE)
        {
            self.nonce = bytes[at + BEFORE.len()..].try_into().ok();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The server version a login ends with, for a server that sends `sent` in
/// pieces of at most `chunk` octets. The password is `secret`.
///
/// # Errors
///
/// The text of the reader's error.
pub fn pg_login(sent: &[u8], chunk: usize) -> Result<String, String> {
    let mut wire = Wire::new(Login {
        rest: sent.to_vec(),
        chunk: chunk.max(1),
        nonce: None,
    });
    let target = PgTarget {
        host: "db.example.com",
        user: "novis",
        password: "secret",
        database: "shop",
        tls: nvs_host::tls::CallPolicy::default(),
        time_zone: 0,
        statement_cache: 4,
    };
    authenticate(&mut wire, &target)
        .map(|startup| startup.server_version)
        .map_err(|why| why.to_string())
}
