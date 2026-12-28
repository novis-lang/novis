//! The parse: headers, encoded words, the two bodies, attachments, names and bounds.

use super::*;
use crate::tests::limit::most_past_the_limit_in;

/// `lines` joined with CRLF, as a message is written on the wire.
fn crlf(lines: &[&str]) -> Vec<u8> {
    lines.join("\r\n").into_bytes()
}

/// A message with every header the readers read, and an encoded subject and name.
// covers: Core\Mail\Message::parse, Core\Mail\Message::messageId, Core\Mail\Message::from
// covers: Core\Mail\Message::to, Core\Mail\Message::cc, Core\Mail\Message::replyTo
// covers: Core\Mail\Message::subject, Core\Mail\Message::date, Core\Mail\Message::header
// covers: Core\Mail\Message::inReplyTo, Core\Mail\Message::references
// covers: Core\Mail\Address::address, Core\Mail\Address::name
#[test]
fn parse_reads_the_headers_and_decodes_encoded_words() {
    let raw = crlf(&[
        "Message-ID: <2b@example.com>",
        "From: =?UTF-8?Q?J=C3=B6rg_Shop?= <shop@example.com>",
        "To: ada@example.com, \"Bo B\" <bo@example.com>",
        "Cc: desk@example.com",
        "Reply-To: help@example.com",
        "Subject: =?UTF-8?B?UmU6IEdyw7zDn2U=?=",
        "Date: Tue, 3 Nov 2026 14:05:09 +0100",
        "In-Reply-To: <1a@example.com>",
        "References: <09@example.com> <1a@example.com>",
        "X-Note: one",
        "x-note: =?UTF-8?Q?tw=C3=B6?=",
        "",
        "Hello.",
    ]);
    let parsed = parse(&raw);
    assert_eq!(parsed.message_id.as_deref(), Some("2b@example.com"));
    assert_eq!(
        parsed.from,
        Some(Mailbox {
            address: "shop@example.com".to_owned(),
            name: "Jörg Shop".to_owned(),
        })
    );
    let addresses = |list: &[Mailbox]| list.iter().map(|m| m.address.clone()).collect::<Vec<_>>();
    assert_eq!(addresses(&parsed.to), ["ada@example.com", "bo@example.com"]);
    assert_eq!(parsed.to[1].name, "Bo B");
    assert_eq!(addresses(&parsed.cc), ["desk@example.com"]);
    assert_eq!(addresses(&parsed.reply_to), ["help@example.com"]);
    assert_eq!(parsed.subject, "Re: Grüße");
    let (at, offset) = parsed.date.expect("the date is read");
    assert_eq!(
        (at.year, at.month, at.day, at.hour, at.minute, at.second),
        (2026, 11, 3, 14, 5, 9)
    );
    assert_eq!(offset, 3600);
    assert_eq!(parsed.in_reply_to.as_deref(), Some("1a@example.com"));
    assert_eq!(parsed.references, ["09@example.com", "1a@example.com"]);
    let notes: Vec<&str> = parsed
        .headers
        .iter()
        .filter(|(name, _)| name == "x-note")
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(notes, ["one", "twö"], "every value, decoded, in order");
}

/// A `multipart/alternative` gives its text part to `text` and its HTML part to `html`, each
/// decoded from its transfer encoding.
// covers: Core\Mail\Message::text, Core\Mail\Message::html
#[test]
fn parse_reads_the_text_and_the_html_body() {
    let raw = crlf(&[
        "From: shop@example.com",
        "Subject: Both",
        "MIME-Version: 1.0",
        "Content-Type: multipart/alternative; boundary=\"b1\"",
        "",
        "--b1",
        "Content-Type: text/plain; charset=utf-8",
        "Content-Transfer-Encoding: quoted-printable",
        "",
        "Gr=C3=BC=C3=9Fe",
        "--b1",
        "Content-Type: text/html; charset=utf-8",
        "Content-Transfer-Encoding: base64",
        "",
        "PHA+SGk8L3A+",
        "--b1--",
        "",
    ]);
    let parsed = parse(&raw);
    assert_eq!(parsed.text.as_deref().map(str::trim_end), Some("Grüße"));
    assert_eq!(parsed.html.as_deref(), Some("<p>Hi</p>"));
    assert!(
        parsed.attachments.is_empty(),
        "a body part is not an attachment"
    );

    let html_only = crlf(&["Content-Type: text/html", "", "<b>x</b>"]);
    let parsed = parse(&html_only);
    assert_eq!(parsed.text, None, "no text/plain part gives no text");
    assert_eq!(parsed.html.as_deref().map(str::trim_end), Some("<b>x</b>"));
}

/// A file part and an inline image are both attachments, with their name, type, bytes and
/// Content-ID.
// covers: Core\Mail\Message::attachments
#[test]
fn parse_reads_attachments_and_inline_parts() {
    let raw = crlf(&[
        "Content-Type: multipart/mixed; boundary=\"m\"",
        "",
        "--m",
        "Content-Type: multipart/related; boundary=\"r\"",
        "",
        "--r",
        "Content-Type: text/html",
        "",
        "<img src=\"cid:logo@example.com\">",
        "--r",
        "Content-Type: image/png",
        "Content-ID: <logo@example.com>",
        "Content-Disposition: inline; filename=\"logo.png\"",
        "Content-Transfer-Encoding: base64",
        "",
        "iVBORw==",
        "--r--",
        "--m",
        "Content-Type: application/pdf; name=\"=?UTF-8?Q?Rechnung_M=C3=A4rz.pdf?=\"",
        "Content-Disposition: attachment",
        "Content-Transfer-Encoding: base64",
        "",
        "JVBERg==",
        "--m--",
        "",
    ]);
    let parsed = parse(&raw);
    assert_eq!(parsed.attachments.len(), 2, "{:?}", parsed.attachments);
    let logo = &parsed.attachments[0];
    assert_eq!(logo.name.as_deref(), Some("logo.png"));
    assert_eq!(logo.media_type, "image/png");
    assert_eq!(logo.data, [0x89, b'P', b'N', b'G']);
    assert_eq!(logo.content_id.as_deref(), Some("logo@example.com"));
    let pdf = &parsed.attachments[1];
    assert_eq!(pdf.name.as_deref(), Some("Rechnung März.pdf"));
    assert_eq!(pdf.media_type, "application/pdf");
    assert_eq!(pdf.data, b"%PDF");
    assert_eq!(pdf.content_id, None);
}

/// A name is cut to its last segment after either separator, and a control byte is removed.
#[test]
fn an_attachment_name_is_its_last_path_segment() {
    assert_eq!(file_name("../../etc/passwd").as_deref(), Some("passwd"));
    assert_eq!(
        file_name("C:\\Users\\x\\report.pdf").as_deref(),
        Some("report.pdf")
    );
    assert_eq!(file_name("/abs/a.txt").as_deref(), Some("a.txt"));
    assert_eq!(
        file_name("in\u{0}voice\r\n.pdf").as_deref(),
        Some("invoice.pdf")
    );
    assert_eq!(file_name("plain.txt").as_deref(), Some("plain.txt"));

    let raw = crlf(&[
        "Content-Type: multipart/mixed; boundary=\"m\"",
        "",
        "--m",
        "Content-Type: text/plain",
        "",
        "body",
        "--m",
        "Content-Type: text/plain",
        "Content-Disposition: attachment; filename=\"../../secret/notes.txt\"",
        "",
        "notes",
        "--m--",
        "",
    ]);
    let parsed = parse(&raw);
    assert_eq!(parsed.attachments.len(), 1, "{:?}", parsed.attachments);
    assert_eq!(parsed.attachments[0].name.as_deref(), Some("notes.txt"));
}

/// A name that is empty, only separators, only control bytes, `.` or `..` is `None`.
#[test]
fn a_name_with_nothing_left_is_null() {
    for written in ["", "/", "dir/", "..\\", "\u{1}\u{7f}", "a/..", "x/.", "  "] {
        assert_eq!(file_name(written), None, "{written:?}");
    }
}

/// `depth` multiparts, one inside the other, with a text part at the bottom.
fn nested(depth: usize) -> Vec<u8> {
    let mut lines = vec!["Subject: deep".to_owned()];
    for level in 0..depth {
        lines.push(format!(
            "Content-Type: multipart/mixed; boundary=\"n{level}\""
        ));
        lines.push(String::new());
        lines.push(format!("--n{level}"));
    }
    lines.push("Content-Type: application/octet-stream".to_owned());
    lines.push("Content-Disposition: attachment; filename=\"deep.bin\"".to_owned());
    lines.push(String::new());
    lines.push("deep".to_owned());
    for level in (0..depth).rev() {
        lines.push(format!("--n{level}--"));
    }
    lines.push(String::new());
    lines.join("\r\n").into_bytes()
}

/// A part nested deeper than the bound is skipped, and the headers above it are still read.
#[test]
fn parse_stops_at_the_nesting_bound() {
    let shallow = parse(&nested(4));
    assert_eq!(shallow.attachments.len(), 1, "a shallow part is read");
    assert_eq!(shallow.attachments[0].name.as_deref(), Some("deep.bin"));

    let deep = parse(&nested(MAX_DEPTH * 2));
    assert_eq!(deep.subject, "deep");
    assert!(
        deep.attachments
            .iter()
            .all(|part| part.name.as_deref() != Some("deep.bin")),
        "the part past the bound is skipped: {:?}",
        deep.attachments
    );
}

/// A message with more parts than the bound keeps the parts before it and no more.
#[test]
#[cfg_attr(
    miri,
    ignore = "parsing past the part bound outlasts Miri's test timeout"
)]
fn parse_stops_at_the_part_count_bound() {
    let mut lines = vec![
        "Subject: many".to_owned(),
        "Content-Type: multipart/mixed; boundary=\"p\"".to_owned(),
        String::new(),
    ];
    for index in 0..MAX_PARTS + 100 {
        lines.push("--p".to_owned());
        lines.push(format!(
            "Content-Disposition: attachment; filename=\"f{index}.bin\""
        ));
        lines.push("Content-Type: application/octet-stream".to_owned());
        lines.push(String::new());
        lines.push(format!("{index}"));
    }
    lines.push("--p--".to_owned());
    let parsed = parse(lines.join("\r\n").as_bytes());
    assert_eq!(parsed.subject, "many");
    let count = parsed.attachments.len();
    assert!(count > 0 && count < MAX_PARTS, "{count} parts were read");
    assert_eq!(parsed.attachments[0].name.as_deref(), Some("f0.bin"));
}

/// Bytes with no header block are an empty message, and so is no input at all.
// covers: Core\Mail\Message::raw
#[test]
fn a_message_with_no_headers_is_an_empty_message() {
    for raw in [&b""[..], b"no header here", b"\x00\xff\xfe"] {
        let parsed = parse(raw);
        assert_eq!(parsed.message_id, None, "{raw:?}");
        assert_eq!(parsed.from, None);
        assert!(parsed.to.is_empty() && parsed.references.is_empty());
        assert_eq!(parsed.subject, "");
        assert_eq!(parsed.date, None);
        assert!(parsed.attachments.is_empty());
        let message = message_of(raw);
        let object = crate::instance::receiver(message, &MESSAGE, "test").expect("a message");
        let kept = crate::instance::slot(object, slot_of("raw"));
        assert_eq!(kept.as_bytes(), Some(raw), "raw() returns the bytes");
        #[expect(
            unsafe_code,
            reason = "the message was built here and nothing else holds it"
        )]
        // SAFETY: `message_of` returns one reference, owned by this test, which the handle
        // adopts and frees.
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(message) });
    }
}

/// Only the first [`MAX_HEADERS`] header lines of a part are read.
#[test]
fn parse_stops_at_the_header_line_bound() {
    let mut lines: Vec<String> = (0..MAX_HEADERS).map(|i| format!("X-Fill: {i}")).collect();
    lines.push("Subject: past the bound".to_owned());
    lines.push(String::new());
    lines.push("body".to_owned());
    let parsed = parse(lines.join("\r\n").as_bytes());
    assert_eq!(parsed.headers.len(), MAX_HEADERS);
    assert_eq!(parsed.subject, "", "a header past the bound is not read");
}

/// The offset `parse` reads from `Date: <written>`, or `None` for a date that is `null`.
fn date_offset(written: &str) -> Option<i32> {
    let raw = format!("Date: {written}\r\n\r\nHi.\r\n");
    parse(raw.as_bytes()).date.map(|(_, offset)| offset)
}

#[test]
fn a_date_with_a_zone_or_year_out_of_range_is_null() {
    assert_eq!(date_offset("Tue, 3 Nov 2026 14:05:09 +0100"), Some(3600));
    assert_eq!(date_offset("Tue, 3 Nov 2026 14:05:09 -0230"), Some(-9000));
    assert_eq!(date_offset("Tue, 3 Nov 2026 14:05:09 +2359"), Some(86_340));
    assert_eq!(
        date_offset("Tue, 3 Nov 2026 14:05:09 +0100 (CET)"),
        Some(3600)
    );
    assert_eq!(date_offset("Tue, 3 Nov 2026 14:05:09 GMT"), Some(0));
    for written in [
        "Tue, 3 Nov 2026 14:05:09 +2400",
        "Tue, 3 Nov 2026 14:05:09 +0199",
        "Tue, 3 Nov 2026 14:05:09 +100",
        "Tue, 3 Nov 2026 14:05:09 +010000",
        "Tue, 3 Nov 12345678901234567890 14:05:09 +0000",
        "Tue, 3 Nov 1850 14:05:09 +0000",
        "Tue, 31 Feb 2026 14:05:09 +0000",
    ] {
        assert_eq!(date_offset(written), None, "{written}");
    }
}

#[test]
fn a_message_id_is_the_first_id_of_its_header() {
    let parsed = parse(b"Message-ID: <a@b> <c@d>\r\n\r\nHi.\r\n");
    assert_eq!(parsed.message_id.as_deref(), Some("a@b"));
}

#[test]
fn a_received_mailbox_that_is_not_an_address_is_left_out() {
    let parsed = parse(
        b"To: <ada>, <ada lovelace@example.org>, @example.org, bo@example.org\r\n\r\nHi.\r\n",
    );
    let read: Vec<&str> = parsed.to.iter().map(|each| each.address.as_str()).collect();
    assert_eq!(read, ["bo@example.org"]);
}

#[test]
fn one_header_gives_at_most_max_list_addresses_and_ids() {
    let to: Vec<String> = (0..=MAX_LIST)
        .map(|i| format!("a{i}@example.org"))
        .collect();
    let ids: Vec<String> = (0..=MAX_LIST)
        .map(|i| format!("<{i}@example.org>"))
        .collect();
    let raw = format!(
        "To: {}\r\nReferences: {}\r\n\r\nHi.\r\n",
        to.join(", "),
        ids.join(" ")
    );
    let parsed = parse(raw.as_bytes());
    assert_eq!(parsed.to.len(), MAX_LIST);
    assert_eq!(parsed.references.len(), MAX_LIST);
}

/// `n*=a'b';=b';=b';` writes the name `n` once, and the parser gives one language for it. A copy of
/// the name for each `=b'` would take the length of the name times the number of values. A comment
/// after the value keeps the name too.
#[test]
fn a_parameter_name_gives_one_language_however_often_it_is_reused() {
    let name = "n".repeat(1000);
    let raw = format!(
        "Content-Type: a/b; {name}*=a'b';{}{}\r\n\r\nHi.\r\n",
        "=b';".repeat(400),
        "=b'(\r\n ".repeat(400),
    );
    let message = mime_parser().parse(raw.as_bytes()).expect("a message");
    let root = message.root();
    let content_type = root.content_type().expect("a content type");
    let languages = content_type
        .attributes()
        .filter(|(name, _)| name.ends_with("-language"))
        .count();
    assert_eq!(languages, 1);
}

/// How many files named `f.bin` the message `raw` has.
fn files_named_f(raw: &str) -> usize {
    parse(raw.as_bytes())
        .attachments
        .iter()
        .filter(|file| file.name.as_deref() == Some("f.bin"))
        .count()
}

/// The parser compares each line that starts with `--` with the boundary, so its length is bounded.
#[test]
fn a_boundary_longer_than_256_bytes_opens_no_multipart() {
    let files = |length: usize| {
        let boundary = "b".repeat(length);
        files_named_f(&format!(
            "Content-Type: multipart/mixed; boundary={boundary}\r\n\r\n--{boundary}\r\n\
             Content-Disposition: attachment; filename=f.bin\r\n\r\nx\r\n--{boundary}--\r\n"
        ))
    };
    assert_eq!(files(256), 1);
    assert_eq!(files(257), 0);
}

/// Each broken part scans the rest of the message. After 32 times its length, or 64 MiB for a short
/// message, the parser opens no multipart, so a correct one after that is one text part.
#[test]
#[cfg_attr(miri, ignore = "it scans 64 MiB")]
fn broken_multiparts_stop_scanning_after_their_bound() {
    let files = |broken: usize| {
        let mut raw = String::from("Content-Type: multipart/mixed; boundary=b\r\n\r\n");
        for part in 0..broken {
            let name = ["c", "d"][part % 2];
            raw += "x--b\r\nContent-Type: multipart/mixed; boundary=";
            raw += name;
            raw += "\r\n\r\n";
        }
        raw += "x--b\r\nContent-Type: multipart/mixed; boundary=good\r\n\r\n--good\r\n\
                Content-Disposition: attachment; filename=f.bin\r\n\r\nx\r\n--good--\r\n";
        raw += &"--\n".repeat(700_000);
        files_named_f(&raw)
    };
    assert_eq!(files(5), 1);
    assert_eq!(files(60), 0);
}

/// The delimiters of the inner multipart are in the middle of a line, so each part asks for the next
/// one at the start of a line. That is the outer one, and its line is long. The parser reads that
/// line once and not once per part.
#[test]
#[cfg(debug_assertions)]
fn a_long_delimiter_line_is_read_once_and_not_once_per_part() {
    const PARTS: usize = 300;
    const LINE: usize = 100_000;
    let mut raw = String::from(
        "Content-Type: multipart/mixed; boundary=outer\r\n\r\n--outer\r\n\
         Content-Type: multipart/mixed; boundary=inner\r\n\r\n",
    );
    for _ in 0..PARTS {
        raw += "x--inner\r\nContent-Disposition: attachment; filename=f.bin\r\n\r\nx\r\n";
    }
    raw += "--outer ";
    raw += &" ".repeat(LINE);
    let before = mail_parser::growth::line_bytes();
    assert_eq!(files_named_f(&raw), PARTS);
    let read = mail_parser::growth::line_bytes() - before;
    assert!(read < 4 * raw.len(), "{read} bytes of {} read", raw.len());
}

/// Each part starts on a folded line with no header name, and every line after it is folded too. The
/// end of such a field is the end of the message. The parser does not search for it once per part,
/// so twice the parts in twice the message read about twice the bytes.
#[test]
#[cfg(debug_assertions)]
fn a_part_that_starts_on_a_folded_line_does_not_read_the_rest_of_the_message() {
    for parts in if cfg!(miri) { [10, 20] } else { [200, 400] } {
        let mut raw = String::from("Content-Type: multipart/mixed; boundary=b\r\n\r\n x--b\r\n");
        raw += &" a\r\n \r\n x--b\r\n".repeat(parts);
        raw += &" y\r\n".repeat(parts * 100);
        let before = mail_parser::growth::line_bytes();
        let message = mail_parser::MessageParser::default().parse(raw.as_bytes());
        let read = mail_parser::growth::line_bytes() - before;
        let found = message.expect("a message").parts().count();
        assert!(found > parts, "{found} parts");
        assert!(read < 4 * raw.len(), "{read} bytes of {} read", raw.len());
    }
}

/// A header line with no colon may have folded lines. The first name on one of them starts a header.
/// Without a name, the next header is read, and a blank folded line ends the headers.
#[test]
fn the_folded_lines_of_a_header_line_with_no_name_are_read_in_order() {
    let named = parse(&crlf(&[
        "junk",
        " more junk",
        " Subject: one",
        " two",
        "Message-ID: <1a@example.com>",
        "",
        "Hello.",
    ]));
    assert_eq!(named.subject, "one two");
    assert_eq!(named.message_id.as_deref(), Some("1a@example.com"));
    let unnamed = parse(&crlf(&[
        "junk",
        "\tmore junk",
        "Subject: one",
        "",
        "Hello.",
    ]));
    assert_eq!(unnamed.subject, "one");
    let ended = parse(&crlf(&["Subject: one", "junk", " ", " To: a@example.com"]));
    assert_eq!(ended.subject, "one");
    assert!(ended.to.is_empty());
}

/// The parser makes a record of many bytes for each short header line, address and id.
/// It asks the request's memory limit before each of its tables grows, so the request is stopped
/// while it parses and not after.
#[test]
#[cfg_attr(miri, ignore = "it parses 2 MB three times")]
fn a_parse_stops_at_the_memory_limit_while_it_reads() {
    const LIMIT: usize = 4 << 20;
    for (what, raw) in [
        ("headers", "x:\n".repeat(700_000)),
        ("addresses", format!("To: {}\n\n", "a,".repeat(1_000_000))),
        ("ids", format!("References: {}\n\n", "<a>".repeat(700_000))),
    ] {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        drop(parse(raw.as_bytes()));
        let peak = ctx.memory_peak();
        assert!(
            peak < 2 * LIMIT,
            "{what}: the request held {peak} bytes under a limit of {LIMIT}"
        );
        assert!(ctx.memory_breach().is_some(), "{what}: nothing was refused");
    }
}

/// The text of a body can take three times the bytes of the mail, because one byte of
/// `windows-1252` may be three bytes of UTF-8. The decoder asks the memory limit for the whole text
/// before it writes any of it.
#[test]
#[cfg_attr(miri, ignore = "it parses 3 MB many times")]
fn the_text_of_a_mail_stops_at_the_memory_limit() {
    const BODY: usize = 3 << 20;
    let mut wrong = Vec::new();
    for (charset, unit) in [
        ("windows-1252", &b"\x80"[..]),
        ("utf-8", b"\xff"),
        ("utf-16be", b"\x30\x42"),
        ("utf-7", b"+MEIwQjBC-"),
        ("utf-7", b"\xff"),
    ] {
        for kind in ["plain", "html"] {
            let mut raw =
                format!("Content-Type: text/{kind}; charset={charset}\r\n\r\n").into_bytes();
            raw.extend(unit.repeat(BODY / unit.len()));
            let past = most_past_the_limit_in(|_ctx| drop(parse(&raw)));
            if past >= 256 << 10 {
                wrong.push(format!("{kind} {charset} {unit:x?}: {past}"));
            }
        }
    }
    assert!(wrong.is_empty(), "bytes past the limit: {wrong:#?}");
}

/// The values of the header lines and a delivery report are copied out of the mail, and each copy
/// asks the memory limit first.
#[test]
#[cfg_attr(miri, ignore = "it parses 3 MB many times")]
fn the_headers_and_the_report_of_a_mail_stop_at_the_memory_limit() {
    let long = |unit: &[u8]| unit.repeat((3 << 20) / unit.len());
    let line = |name: &str, unit: &[u8], end: &str| {
        [
            name.as_bytes(),
            b": ",
            &long(unit),
            end.as_bytes(),
            b"\r\n\r\n",
        ]
        .concat()
    };
    let report = |encoding: &str, unit: &[u8]| {
        let head = format!(
            "Content-Type: multipart/report; report-type=delivery-status; boundary=b\r\n\r\n\
             --b\r\nContent-Type: message/delivery-status\r\n\
             Content-Transfer-Encoding: {encoding}\r\n\r\n"
        );
        [head.as_bytes(), &long(unit), b"\r\n--b--\r\n"].concat()
    };
    let past = [
        ("subject", line("Subject", b"a", "")),
        ("other", line("X-Other", b"a", "")),
        ("name", line("From", b"a", " <a@example.com>")),
        ("id", line("Message-ID", b"a", "@example.com>")),
        ("references", line("References", b"<a@b.c> ", "")),
        (
            "date",
            [
                b"Date: Mon, 1 Jan 2024 10:00:00 +0000 (",
                &long(b"\xff")[..],
                b")\r\n\r\n",
            ]
            .concat(),
        ),
        (
            "encoded",
            line(
                "Subject",
                b"=?windows-1252?q?\x80\x80\x80\x80\x80\x80?= ",
                "",
            ),
        ),
        (
            "one word",
            line("Subject: =?windows-1252?q?", b"\x80", "?="),
        ),
        ("folded", line("Subject", b"aaaaaaaa\r\n ", "")),
        ("names", line("From", b"\"\xff\" <a@b.c>, ", "")),
        ("type", line("Content-Type: text/plain; name", b"a", "")),
        (
            "file",
            line(
                "Content-Disposition: attachment; filename*=windows-1252''",
                b"%80",
                "",
            ),
        ),
        (
            "file word",
            line(
                "Content-Type: text/plain; name==?windows-1252?q?",
                b"\x80",
                "?=",
            ),
        ),
        (
            "from word",
            line("From: =?windows-1252?q?", b"\x80", "?= <a@b.c>"),
        ),
        ("from pieces", line("From", b"a (b) \"c\" ", "<a@b.c>")),
        (
            "from words",
            line("From", b"=?windows-1252?q?\x80?= x ", "<a@b.c>"),
        ),
        ("from comments", line("From", b"a (b) c@d.e, ", "")),
        ("keyword tokens", line("Keywords", b"a ", "")),
        ("keyword lines", line("Keywords", b"a\r\n ", "")),
        (
            "keyword words",
            line("Keywords", b"=?windows-1252?q?\x80?= x ", ""),
        ),
        (
            "type words",
            line(
                "Content-Type: text/plain; name=",
                b"=?windows-1252?q?\x80?= x ",
                "",
            ),
        ),
        (
            "type lines",
            line("Content-Type: text/plain; name=\"", b"aaaaaaaa\r\n ", "\""),
        ),
        (
            "type language",
            line("Content-Type: text/plain; ", b"a", "*=a'b'c"),
        ),
        (
            "type sections",
            line("Content-Type: text/plain", b"; n*1=a", ""),
        ),
        (
            "parts",
            [
                b"Content-Type: multipart/mixed; boundary=b\r\n\r\n",
                &long(b"--b\r\n\r\n")[..],
            ]
            .concat(),
        ),
        (
            "keywords",
            line("Keywords", b"=?windows-1252?q?\x80\x80?= x, ", ""),
        ),
        (
            "keyword",
            line("Keywords: =?windows-1252?q?", b"\x80", "?="),
        ),
        ("report", report("8bit", b"\xff")),
        (
            "report groups",
            report("8bit", &[&b"a:\r\n".repeat(900)[..], b"\r\n"].concat()),
        ),
        ("report lines", report("8bit", b"a:\r\n")),
        ("encoded report", report("base64", b"////")),
    ]
    .map(|(what, raw)| (what, most_past_the_limit_in(|_ctx| drop(parse(&raw)))));
    assert!(
        past.iter().all(|(_, most)| *most < 256 << 10),
        "bytes past the limit: {past:#?}"
    );
}

/// Every seed under `fuzz/seeds/mail_parse/` parses without a panic, and its instance's slots
/// fit their types.
#[test]
fn parse_never_panics_on_the_fuzz_corpus() {
    let dir = nvs_repo::path("fuzz/seeds/mail_parse");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("the seed corpus is committed") {
        let path = entry.expect("a directory entry").path();
        let raw = std::fs::read(&path).expect("a seed reads");
        // The few large seeds are most of the corpus, and Miri takes minutes to parse them.
        if cfg!(miri) && raw.len() > 4096 {
            continue;
        }
        let message = crate::fuzz::mail_parse(&raw);
        crate::fuzz::check_fields(message.get())
            .unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        seen += 1;
    }
    assert!(seen > 0, "no seed was found under {}", dir.display());
}
