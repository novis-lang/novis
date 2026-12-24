use nvs_db::fuzz::{
    PgOutcome, PgReply, PgValue, pg_batch, pg_login, pg_offers_tls, pg_reset, pg_statement,
    pg_value,
};

/// The type OIDs the value reader has a rule for, one array of each kind of
/// element it reads apart, and one type it has no rule for.
const TYPES: [u32; 26] = [
    16, 17, 20, 21, 23, 25, 26, 114, 700, 701, 790, 1042, 1043, 1082, 1083, 1114, 1184, 1560, 1700,
    2950, 1000, 1001, 1007, 1009, 1185, 869,
];

/// The most iterations a login in a check may ask for. More of them only cost
/// time, and the driver's own ceiling has a test.
const MOST_ITERATIONS: u64 = 1000;

/// The commands of one reset, each with an end of its own.
const RESET_COMMANDS: usize = 10;

/// The readers of a PostgreSQL server's replies must not panic on any bytes,
/// and what they give is no larger than the bytes it was read from.
///
/// The first byte chooses the exchange, and the rest is what the server sends:
/// 0 is a statement, 1 a login, 2 a batch of three executions, 3 the reset
/// between two requests, and 4 the answer to a request for TLS. For 5, the next
/// byte chooses a column's type and the rest is the text of one value.
///
/// The result is the same for any cut of the bytes. Two errors count as the
/// same result. A connection that may be used again has read the message that
/// ends each command.
pub fn postgres(data: &[u8]) {
    let Some((choice, sent)) = data.split_first() else {
        return;
    };
    match choice % 6 {
        0 => {
            let whole = pg_statement(sent, usize::MAX);
            reusable(&whole, sent, 1);
            if let Ok(reply) = &whole.result {
                statement(reply, sent);
            }
            for chunk in [1, 7] {
                same(&pg_statement(sent, chunk), &whole);
            }
        }
        1 => login(sent),
        2 => {
            let whole = pg_batch(sent, usize::MAX, 3);
            reusable(&whole, sent, 3);
            for chunk in [1, 7] {
                same(&pg_batch(sent, chunk, 3), &whole);
            }
        }
        3 => {
            let whole = pg_reset(sent, usize::MAX);
            reusable(&whole, sent, RESET_COMMANDS);
            for chunk in [1, 7] {
                same(&pg_reset(sent, chunk), &whole);
            }
        }
        4 => {
            let loopback = pg_offers_tls(sent, true);
            let remote = pg_offers_tls(sent, false);
            assert_eq!(remote == Ok(true), sent.first() == Some(&b'S'));
            // Only a loopback server may go on without TLS.
            assert_ne!(remote, Ok(false));
            assert_eq!(loopback == Ok(false), sent.first() == Some(&b'N'));
        }
        _ => {
            if let Some((kind, body)) = sent.split_first() {
                let oid = TYPES[usize::from(*kind) % TYPES.len()];
                for modifier in [-1, 1] {
                    if let Some(value) = pg_value(oid, modifier, body) {
                        accepted(&value, body.len());
                    }
                }
            }
        }
    }
}

/// Both cuts of the bytes gave the same result.
fn same<T: std::fmt::Debug + PartialEq>(cut: &PgOutcome<T>, whole: &PgOutcome<T>) {
    assert_eq!(cut.idle, whole.idle, "a cut changes the connection's state");
    if cut.result.is_err() && whole.result.is_err() {
        return;
    }
    assert_eq!(cut.result, whole.result, "a cut changes the result");
}

/// A connection that may be used again read at least `ends` messages that end
/// a command, and a result always leaves such a connection.
fn reusable<T>(outcome: &PgOutcome<T>, sent: &[u8], ends: usize) {
    if outcome.idle {
        assert!(
            ready_messages(sent) >= ends,
            "the connection is reused before the server ended the command"
        );
    } else {
        assert!(outcome.result.is_err(), "a result on a broken connection");
    }
}

/// How many `ReadyForQuery` messages `sent` starts with, read by the length of
/// each message.
fn ready_messages(mut sent: &[u8]) -> usize {
    let mut found = 0;
    while let Some(([tag, length @ ..], _)) = sent.split_first_chunk::<5>() {
        let length = usize::try_from(u32::from_be_bytes(*length)).unwrap_or(usize::MAX);
        let Some(rest) = length.checked_add(1).and_then(|end| sent.get(end..)) else {
            break;
        };
        if length < 4 {
            break;
        }
        found += usize::from(*tag == b'Z');
        sent = rest;
    }
    found
}

/// What holds for every `reply` that was read from `sent`.
fn statement(reply: &PgReply, sent: &[u8]) {
    // A column is described in at least 19 bytes.
    assert!(reply.columns.len() * 19 <= sent.len());
    // A row is at least 7 bytes. Each value has a length of 4 bytes, but for
    // the one that stands for the columns a row does not have.
    assert!(reply.rows.len() * 7 <= sent.len());
    let values: usize = reply
        .rows
        .iter()
        .map(|row| row.len() - usize::from(!row.is_empty()))
        .sum();
    assert!(values * 4 <= sent.len());
    for value in reply.rows.iter().flatten().flatten() {
        accepted(value, sent.len());
    }
}

/// What holds for every `value` read from a text of at most `length` bytes.
fn accepted(value: &PgValue, length: usize) {
    match value {
        PgValue::Text(text) => assert!(text.len() <= length),
        PgValue::Bytes(bytes) => assert!(bytes.len() <= length),
        PgValue::Date(_, month, day) => {
            assert!((1..=12).contains(month) && (1..=31).contains(day));
        }
        PgValue::Time(hour, minute, second, nanosecond) => {
            assert!(*hour <= 24 && *minute < 60 && *second <= 60);
            assert!(*nanosecond < 1_000_000_000);
        }
        PgValue::Moment(date, time, offset) => {
            accepted(date, length);
            accepted(time, length);
            assert!(offset.is_none_or(|offset| offset.abs() < 19 * 3600));
        }
        PgValue::Array(items) => {
            // An element is at least one byte, and a comma or a brace.
            assert!(items.len() * 2 <= length, "{} items", items.len());
            for item in items {
                accepted(item, length);
            }
        }
        PgValue::Null
        | PgValue::Bool(_)
        | PgValue::Int(_)
        | PgValue::UInt(_)
        | PgValue::Float(_)
        | PgValue::Decimal(_)
        | PgValue::Uuid(_) => {}
    }
}

/// Logs in to a server that sends `sent`, whole and in small pieces.
fn login(sent: &[u8]) {
    if asks_for_more_than(sent, MOST_ITERATIONS) {
        return;
    }
    let whole = pg_login(sent, usize::MAX);
    if let Ok(version) = &whole {
        assert!(version.len() <= sent.len());
    }
    for chunk in [1, 7] {
        match (&whole, &pg_login(sent, chunk)) {
            (Err(_), Err(_)) => {}
            (whole, cut) => assert_eq!(cut, whole, "pieces of {chunk} change the result"),
        }
    }
}

/// Whether `sent` has an iteration count over `most`.
fn asks_for_more_than(sent: &[u8], most: u64) -> bool {
    sent.windows(2)
        .enumerate()
        .filter(|(_, found)| found == b"i=")
        .any(|(at, _)| {
            let count = sent[at + 2..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .fold(0u64, |count, digit| {
                    count
                        .saturating_mul(10)
                        .saturating_add(u64::from(digit - b'0'))
                });
            count > most
        })
}
