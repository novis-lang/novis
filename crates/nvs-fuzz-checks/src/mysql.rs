use nvs_db::fuzz::{
    MYSQL_MAX_LOGIN_PACKETS, MySqlColumnBytes, MySqlFuzzRow, MySqlFuzzValue, mysql_answer,
    mysql_batch, mysql_login, mysql_roles, mysql_row, mysql_settled, mysql_statement,
    mysql_statement_dropped, mysql_upgrade,
};

/// The fewest bytes a server sends for one column definition: the header of its
/// packet, five empty names and the 13 fixed bytes.
const SHORTEST_COLUMN: usize = 4 + 5 + 13;

/// The fewest bytes a server sends for one row: the header of its packet, the
/// byte that starts a row and one byte of the null bitmap.
const SHORTEST_ROW: usize = 4 + 1 + 1;

/// The reader of a MySQL or MariaDB server's replies must not panic on any
/// bytes, and what it gives is no larger than the bytes it was read from. A
/// connection it calls usable has been read to the end of a packet, so the next
/// request never reads the rest of this one's reply.
///
/// The first byte chooses the exchange, and the rest is what the server sends:
///
/// - 0: a greeting and the answers to a MySQL login
/// - 1: the same for a MariaDB login
/// - 2: the answers to a prepare and an execute, with every row
/// - 3: the answers to a prepare and three executes
/// - 4: one row packet. A byte with the number of columns and five bytes for
///   each column come before it: the type code, two of flags, the character set
///   and the length
/// - 5: the answer to the question for the login's roles
/// - 6: the answer to a statement that was stopped
/// - 7: the rows of a statement that was stopped
///
/// The result is the same for any cut of the bytes.
pub fn mysql(data: &[u8]) {
    let Some((choice, sent)) = data.split_first() else {
        return;
    };
    match choice % 8 {
        0 => login(sent, false),
        1 => login(sent, true),
        2 => statement(sent),
        3 => batch(sent),
        4 => row(sent),
        5 => {
            roles(sent, false);
            roles(sent, true);
        }
        6 => settled(sent, false),
        _ => settled(sent, true),
    }
}

/// What `read` gives for the whole input. Pieces of 1 and 7 bytes give the same.
fn for_any_cut<T: PartialEq + std::fmt::Debug>(read: impl Fn(usize) -> T) -> T {
    let whole = read(usize::MAX);
    for chunk in [1, 7] {
        assert_eq!(read(chunk), whole, "pieces of {chunk} change the result");
    }
    whole
}

/// Checks that the first `taken` bytes of `sent` are whole packets.
fn on_a_boundary(sent: &[u8], taken: usize) {
    let mut rest = sent
        .get(..taken)
        .expect("no more is read than the server sent");
    while let Some((&[low, middle, high, _], body)) = rest.split_first_chunk::<4>() {
        let length = usize::from(low) | (usize::from(middle) << 8) | (usize::from(high) << 16);
        rest = body
            .get(length..)
            .expect("a usable connection was read to the end of a packet");
    }
    assert!(rest.is_empty(), "a usable connection ends inside a header");
}

/// A login sends a bounded number of packets, and it sends the password itself
/// only to a server that asks for the one plugin that does so. No byte that
/// arrived before the encryption is read after it.
fn login(sent: &[u8], maria: bool) {
    let login = for_any_cut(|chunk| mysql_login(sent, chunk, maria));
    assert!(
        login.packets <= MYSQL_MAX_LOGIN_PACKETS,
        "{} packets",
        login.packets
    );
    if login.password_sent {
        assert!(!maria, "a MariaDB login sent the password");
        let asked = b"caching_sha2_password";
        assert!(
            sent.windows(asked.len()).any(|window| window == asked),
            "the password went to a server that never asked for it"
        );
    }
    if let Some((banner, _)) = &login.greeting {
        // A byte that is not UTF-8 becomes a character of three bytes.
        assert!(banner.len() <= sent.len() * 3);
    }
    if let Some(taken) = login.open {
        assert!(login.greeting.is_some());
        on_a_boundary(sent, taken);
    }

    // A server that says more than its greeting is refused only where the rest
    // arrived with it, so the two cuts may differ here.
    for chunk in [usize::MAX, 1] {
        if let Some(carried) = mysql_upgrade(sent, chunk) {
            assert_eq!(carried, 0, "bytes sent in the clear are kept");
        }
    }
}

/// Reads a statement's whole result, and checks each row. A result that is
/// dropped unread leaves the connection at the same byte.
fn statement(sent: &[u8]) {
    let read = for_any_cut(|chunk| mysql_statement(sent, chunk));
    assert!(read.columns.len() * SHORTEST_COLUMN <= sent.len());
    assert!(read.rows.len() * SHORTEST_ROW <= sent.len());
    let packets: usize = read.rows.iter().map(|row| row.packet).sum();
    assert!(packets <= sent.len());
    for row in &read.rows {
        accepted(row, read.columns.len());
    }
    if let Some(taken) = read.idle {
        on_a_boundary(sent, taken);
    }
    if read.complete {
        assert!(read.idle.is_some(), "a complete result left {read:?}");
    }
    let dropped = for_any_cut(|chunk| mysql_statement_dropped(sent, chunk));
    assert_eq!(dropped, read.idle, "a dropped result ends elsewhere");
}

/// What holds for every `row` of `columns` columns.
fn accepted(row: &MySqlFuzzRow, columns: usize) {
    assert_eq!(row.cells, columns);
    assert_eq!(row.values.len(), columns);
    // The cells are in order, and none reaches into another or past the packet.
    let mut before = 1;
    for &(start, end) in &row.spans {
        assert!(before <= start && start <= end, "{row:?}");
        before = end;
    }
    assert!(before <= row.packet, "{row:?}");

    let held: usize = row
        .values
        .iter()
        .map(|value| match value {
            Some(MySqlFuzzValue::Text(text)) => text.len(),
            Some(MySqlFuzzValue::Bytes(octets)) => octets.len(),
            _ => 0,
        })
        .sum();
    assert!(held <= row.packet, "{held} bytes out of {}", row.packet);
}

/// A batch that succeeds leaves a usable connection.
fn batch(sent: &[u8]) {
    let read = for_any_cut(|chunk| mysql_batch(sent, chunk));
    if read.affected.is_some() {
        assert!(read.idle.is_some(), "a complete batch left {read:?}");
    }
    if let Some(taken) = read.idle {
        on_a_boundary(sent, taken);
    }
}

/// Reads one row packet behind the columns the input describes.
fn row(input: &[u8]) {
    let Some((count, rest)) = input.split_first() else {
        return;
    };
    let count = usize::from(count % 16);
    let Some((described, packet)) = rest.split_at_checked(count * size_of::<MySqlColumnBytes>())
    else {
        return;
    };
    let (described, _) = described.as_chunks();
    if let Some(row) = mysql_row(described, packet) {
        assert_eq!(row.packet, packet.len());
        accepted(&row, described.len());
    }
}

/// The statement that sets the roles again has one role in it, whatever name a
/// MariaDB server gives.
fn roles(sent: &[u8], maria: bool) {
    let Some((statement, taken)) = for_any_cut(|chunk| mysql_roles(sent, chunk, maria)) else {
        return;
    };
    on_a_boundary(sent, taken);
    let role = statement
        .strip_prefix("SET ROLE ")
        .expect("a statement that sets a role");
    // Each backtick of a name is written twice.
    assert!(role.len() <= sent.len() * 2 + "NONE".len());
    if maria && role != "NONE" {
        let name = role
            .strip_prefix('`')
            .and_then(|name| name.strip_suffix('`'))
            .expect("a quoted name");
        assert!(
            !name.replace("``", "").contains('`'),
            "{statement:?} has text outside the name"
        );
    }
}

/// A stopped statement's connection is usable again only at the end of a packet,
/// and that is where reading the same answer in full ends.
fn settled(sent: &[u8], rows: bool) {
    let settled = for_any_cut(|chunk| mysql_settled(sent, chunk, rows));
    if let Some(taken) = settled {
        on_a_boundary(sent, taken);
    }
    if !rows {
        let read = for_any_cut(|chunk| mysql_answer(sent, chunk));
        if let (Some(settled), Some(read)) = (settled, read) {
            assert_eq!(settled, read, "a stopped statement ends elsewhere");
        }
    }
}
