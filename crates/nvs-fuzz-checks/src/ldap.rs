use nvs_ldap::ber;
use nvs_ldap::fuzz::{Found, SearchKind, messages, ranges_merged, search};
use nvs_ldap::proto::{self, Control, Incoming, LdapResult, Op};
use nvs_ldap::value;
use nvs_ldap::{Dn, Entry, Error, Filter, Kind, MAX_FILTER_DEPTH, Schema, Sid, Url};

/// The longest header an element has: a tag, a count and four length bytes.
const LONGEST_HEADER: usize = 6;

/// The readers of what an LDAP directory server sends must not panic on any
/// bytes, and what they give is no larger than the bytes allow.
///
/// The first byte chooses the reader, and the rest is what it reads:
///
/// - 0: a stream of messages.
/// - 1, 2 and 3: the answers to a paged search, to a window and to a DirSync.
/// - 4: a stream whose first entry has ranged attributes, and whose other
///   entries answer the follow-ups.
/// - 5: one message, and the value of a response control.
/// - 6: a DN, or two DNs with a line feed between them.
/// - 7: a DN and the value of a new level. The next byte is the DN's length.
/// - 8: the binary value of a GUID or a SID.
/// - 9: a text value: a number, a time, a SID, a URL or a ranged name.
/// - 10: the result code in one byte, and the diagnostic of a failure.
/// - 11: attribute type descriptions, one in each line.
/// - 12: a filter's text.
/// - 13: a filter's encoding.
///
/// Messages give the same result for any cut of their bytes. A DN has no more
/// levels than its parts say, because a level that a value adds would name an
/// entry that the program did not choose.
pub fn ldap(data: &[u8]) {
    let Some((choice, rest)) = data.split_first() else {
        return;
    };
    match choice % 14 {
        0 => stream(rest),
        1 => searched(rest, SearchKind::Paged),
        2 => searched(rest, SearchKind::Window),
        3 => searched(rest, SearchKind::Sync),
        4 => ranged(rest),
        5 => one_message(rest),
        6 => names(&String::from_utf8_lossy(rest)),
        7 => new_level(rest),
        8 => binary_value(rest),
        9 => text_value(rest),
        10 => failure(rest),
        11 => schema(rest),
        12 => filter_text(&String::from_utf8_lossy(rest)),
        _ => filter_encoding(rest),
    }
}

/// Reads `sent` as messages, whole and in small pieces.
fn stream(sent: &[u8]) {
    let whole = messages(sent, usize::MAX);
    let held: usize = whole.0.iter().map(least_size).sum();
    assert!(held <= sent.len(), "{held} bytes out of {}", sent.len());
    for chunk in [1, 7] {
        let cut = messages(sent, chunk);
        assert_eq!(cut, whole, "pieces of {chunk} change the result");
    }
}

/// The least bytes a server needs to send `message`. Each item has a header of
/// at least two bytes.
fn least_size(message: &Incoming) -> usize {
    let texts = |list: &[String]| -> usize { list.iter().map(|text| text.len() + 2).sum() };
    // A byte that is not UTF-8 becomes a character of three bytes.
    let result = |result: &LdapResult| result.diagnostic.len() / 3 + texts(&result.referrals);
    let op = match &message.op {
        Op::SearchEntry(entry) => entry_size(entry),
        Op::SearchReference(urls) => texts(urls),
        Op::Extended {
            result: read,
            name,
            value,
        } => {
            result(read)
                + name.as_ref().map_or(0, |name| name.len() + 2)
                + value.as_ref().map_or(0, |value| value.len() + 2)
        }
        Op::BindResponse(read) | Op::SearchDone(read) | Op::Written(read) | Op::Compared(read) => {
            result(read)
        }
        Op::Other(_) => 0,
    };
    let controls: usize = message
        .controls
        .iter()
        .map(|control| control.oid.len() + control.value.as_ref().map_or(0, Vec::len) + 4)
        .sum();
    op + controls
}

/// The least bytes a server needs to send `entry`.
fn entry_size(entry: &Entry) -> usize {
    let attributes: usize = entry
        .attributes
        .iter()
        .map(|attribute| {
            let values: usize = attribute.values.iter().map(|value| value.len() + 2).sum();
            attribute.name.len() + 2 + values
        })
        .sum();
    entry.dn.len() + 2 + attributes
}

/// Reads `sent` as the answers to a search, whole and in small pieces.
fn searched(sent: &[u8], kind: SearchKind) {
    let whole = search(sent, usize::MAX, kind);
    accepted(&whole, sent, kind);
    for chunk in [1, 7] {
        let cut = search(sent, chunk, kind);
        assert_eq!(cut, whole, "pieces of {chunk} change the result");
    }
}

/// What holds for every result of a search of `kind` over `sent`.
fn accepted(found: &Found, sent: &[u8], kind: SearchKind) {
    let entries: usize = found.entries.iter().map(entry_size).sum();
    let references: usize = found.references.iter().map(|url| url.len() + 2).sum();
    let held = entries + references + found.cookie.len();
    assert!(held <= sent.len(), "{held} bytes out of {}", sent.len());
    match kind {
        SearchKind::Paged => {
            assert_eq!(found.total, None);
            // A search ends without an error only where the server says so.
            if found.stopped.is_none() {
                assert!(found.cookie.is_empty());
                assert_ne!(found.pages, 0);
            }
        }
        SearchKind::Window => {
            assert!(found.pages <= 1);
            assert_eq!(found.total.is_some(), found.stopped.is_none());
        }
        SearchKind::Sync => assert_eq!(found.total, None),
    }
}

/// Merges the ranged attributes of the first entry in `sent` with the entries
/// after it.
fn ranged(sent: &[u8]) {
    let mut entries =
        messages(sent, usize::MAX)
            .0
            .into_iter()
            .filter_map(|message| match message.op {
                Op::SearchEntry(entry) => Some(entry),
                _ => None,
            });
    let Some(first) = entries.next() else {
        return;
    };
    let answers: Vec<Entry> = entries.collect();
    let count = |entry: &Entry| -> usize {
        entry
            .attributes
            .iter()
            .map(|attribute| attribute.values.len())
            .sum()
    };
    let (dn, own, attributes) = (first.dn.clone(), count(&first), first.attributes.len());
    let most: Vec<usize> = answers.iter().map(count).collect();
    let Ok((merged, used)) = ranges_merged(first, answers) else {
        return;
    };
    assert_eq!(merged.dn, dn);
    assert!(merged.attributes.len() <= attributes);
    let held = count(&merged);
    let followed: usize = most[..used].iter().sum();
    assert!(
        (own..=own + followed).contains(&held),
        "{held} values out of {own} and {followed}"
    );
}

/// Reads `bytes` as one message and as the value of each response control.
fn one_message(bytes: &[u8]) {
    let whole = ber::header(bytes);
    for end in 0..bytes.len().min(LONGEST_HEADER) {
        match (ber::header(&bytes[..end]), &whole) {
            (Ok(None), _) | (Err(_), Err(_)) => {}

            (early, _) => assert_eq!(early, whole, "{end} bytes give another header"),
        }
    }
    let decoded = proto::decode(bytes);
    if let Ok(message) = &decoded {
        assert!(least_size(message) <= bytes.len());
        for control in &message.controls {
            response_control(control);
        }
        let Ok(Some((head, length))) = whole else {
            panic!("a message with no header: {message:?}");
        };
        assert!(head <= LONGEST_HEADER && length <= ber::MAX_LENGTH);
        let cut = proto::decode(&bytes[..head + length - 1]);
        assert!(cut.is_err(), "a message with no last byte: {cut:?}");
    }
    response_control(&Control {
        oid: String::new(),
        critical: false,
        value: Some(bytes.to_vec()),
    });
}

/// Reads `control` as each control a server sends back.
fn response_control(control: &Control) {
    let sent = control.value.as_ref().map_or(0, Vec::len);
    if let Ok(cookie) = control.paged_cookie() {
        assert!(cookie.len() < sent);
    }
    if let Ok((_, cookie)) = control.dir_sync_answer() {
        assert!(cookie.len() < sent);
    }
    let _ = control.window_total();
}

/// Reads `text` as one DN, or as two with a line feed between them.
fn names(text: &str) {
    let (one, other) = text.split_once('\n').unwrap_or((text, text));
    let (one, other) = (name(one), name(other));
    if let (Some(one), Some(other)) = (one, other) {
        assert_eq!(one.same(&other), other.same(&one), "{one:?} and {other:?}");
        assert_eq!(
            one.same(&other),
            one.is_within(&other) && other.is_within(&one)
        );
    }
}

/// The DN `text` is, after what holds for every DN is checked.
fn name(text: &str) -> Option<Dn> {
    match Dn::parse(text) {
        Ok(dn) => {
            let written = dn.to_text();
            // A control character of one byte is written in three.
            assert!(written.len() <= text.len() * 3);
            assert_eq!(Dn::parse(&written).as_ref(), Ok(&dn), "{written:?}");
            assert!(dn.same(&dn));
            if let Some(parent) = dn.clone().parent() {
                assert_eq!(parent.rdns(), &dn.rdns()[1..]);
                assert!(dn.is_within(&parent) && !parent.is_within(&dn));
            }
            Some(dn)
        }
        Err(error) => {
            assert!((1..=text.chars().count() + 1).contains(&error.position));
            None
        }
    }
}

/// Adds a level to a DN. The first byte of `rest` is how many bytes the DN's
/// text has, and the value of the new level is after it.
fn new_level(rest: &[u8]) {
    let Some((at, rest)) = rest.split_first() else {
        return;
    };
    let (parent, value) = rest.split_at(usize::from(*at).min(rest.len()));
    let value = String::from_utf8_lossy(value);
    let Ok(parent) = Dn::parse(&String::from_utf8_lossy(parent)) else {
        return;
    };
    let Ok(child) = parent.clone().child("CN", &value) else {
        assert!(value.is_empty());
        return;
    };
    let read = Dn::parse(&child.to_text()).expect("a DN reads its own text");
    assert_eq!(read, child);
    assert_eq!(read.rdns().len(), parent.rdns().len() + 1);
    assert_eq!(read.rdn().parts().len(), 1);
    assert_eq!(read.rdn().first().value, value);
    // A rename sends this level alone.
    let level = Dn::parse(&child.rdn().to_text()).expect("a level is a DN");
    assert_eq!(level.rdns(), &child.rdns()[..1]);
    assert_eq!(read.parent(), Some(parent));
}

/// Reads `bytes` as a GUID and as a SID.
fn binary_value(bytes: &[u8]) {
    if let Ok(octets) = value::uuid_from_guid(bytes) {
        let back = value::uuid_from_guid(&octets).expect("16 bytes are a GUID");
        assert_eq!(back, bytes);
    }
    if let Ok(sid) = Sid::from_bytes(bytes) {
        assert_eq!(sid.to_bytes(), bytes);
        every_sid(&sid);
    }
}

/// What holds for every SID.
fn every_sid(sid: &Sid) {
    assert_eq!(Sid::parse(&sid.to_text()).as_ref(), Ok(sid));
    let bytes = sid.to_bytes();
    assert_eq!(Sid::from_bytes(&bytes).as_ref(), Ok(sid));
    if let Some(domain) = sid.domain() {
        assert_eq!(domain.to_bytes().len() + 4, bytes.len());
    }
}

/// Reads `bytes` as each form of a text value.
fn text_value(bytes: &[u8]) {
    let _ = value::boolean(bytes);
    let _ = value::account_type(bytes);
    if let Ok(number) = value::int(bytes) {
        assert_eq!(value::int(number.to_string().as_bytes()), Ok(number));
    }
    if let Ok(Some(nanos)) = value::filetime(bytes) {
        let written = value::filetime_text(nanos).expect("a time that was read is written");
        assert_eq!(value::filetime(written.as_bytes()), Ok(Some(nanos)));
    }
    if let Ok(Some(length)) = value::interval(bytes) {
        assert!(length >= 0);
        let written = value::interval_text(length);
        assert_eq!(value::interval(written.as_bytes()), Ok(Some(length)));
    }
    if let Ok(bits) = value::flag_field(bytes) {
        let written = value::flag_text(bits);
        let read = value::flag_field(written.as_bytes()).expect("a flag field reads its own text");
        assert_eq!(value::with_flags(read, []), value::with_flags(bits, []));
    }
    if let Ok(time) = value::generalized_time(bytes) {
        assert!((0..=9999).contains(&time.year));
        assert!((1..=12).contains(&time.month) && (1..=31).contains(&time.day));
        assert!(time.hour <= 23 && time.minute <= 59 && time.second <= 60);
        assert!(time.nanosecond < 1_000_000_000);
        assert!(time.offset.abs() < 24 * 3600);
    }
    let text = String::from_utf8_lossy(bytes);
    if let Ok(sid) = Sid::parse(&text) {
        every_sid(&sid);
    }
    if let Some(url) = Url::parse(&text) {
        assert_ne!(url.port, 0);
        assert!(!url.host.is_empty() && url.host.len() < text.len());
        assert!(!url.host.contains(['/', '@', '?', '#', '%', ' ', '\0']));
    }
    if let Some(range) = nvs_ldap::ranged::parse(&text) {
        assert!(range.plain.len() < text.len());
    }
}

/// Reads the first byte of `rest` as a failure's code, and the rest as its
/// diagnostic.
fn failure(rest: &[u8]) {
    let Some((code, diagnostic)) = rest.split_first() else {
        return;
    };
    let diagnostic = String::from_utf8_lossy(diagnostic);
    let code = u32::from(*code);
    let error = Error::from_result("the bind", code, &diagnostic);
    assert_eq!(error.code(), Some(code));
    assert!(error.message().len() <= diagnostic.len() + 64);
    // The text of the server never makes a wrong password a passing state.
    if code == 49 {
        assert!(matches!(
            error.kind(),
            Kind::InvalidCredentials
                | Kind::NotAllowedNow
                | Kind::PasswordExpired
                | Kind::AccountDisabled
                | Kind::AccountExpired
                | Kind::MustChangePassword
                | Kind::AccountLocked
        ));
    }
}

/// Reads each line of `rest` as an attribute type description.
fn schema(rest: &[u8]) {
    let schema = Schema::parse(rest.split(|byte| *byte == b'\n'));
    // Each name has a byte before or after it that is no part of a name.
    assert!(schema.len() * 2 <= rest.len());
    let _ = schema.syntax("cn");
}

/// Reads `text` as a filter, and checks that what is sent for it is the same
/// filter.
fn filter_text(text: &str) {
    match Filter::parse(text) {
        Ok(filter) => {
            let written = filter.to_text();
            assert!(written.len() <= text.len() * 3);
            assert_eq!(Filter::parse(&written).as_ref(), Ok(&filter), "{written:?}");
            every_filter(&filter);
        }
        Err(error) => assert!((1..=text.chars().count() + 1).contains(&error.position)),
    }
}

/// Reads `bytes` as a filter's encoding.
fn filter_encoding(bytes: &[u8]) {
    // The walk that reads headers alone passes every filter the reader does.
    let depth = Filter::depth_of(bytes);
    if let Ok(filter) = Filter::from_ber(bytes) {
        assert!(depth.is_ok(), "{depth:?}");
        assert!(filter.to_text().len() <= bytes.len() * 3);
        every_filter(&filter);
    }
}

/// What holds for every filter.
fn every_filter(filter: &Filter) {
    let sent = filter.to_ber();
    let depth = Filter::depth_of(&sent).expect("a filter reads its own encoding");
    assert!((1..=MAX_FILTER_DEPTH).contains(&depth));
    assert_eq!(Filter::from_ber(&sent).as_ref(), Ok(filter));
    let _ = filter.attributes();
}
