//! uuencoded blocks in a text body, a block with a bad line, and an `x-uuencode` part.

use super::*;
use crate::mail::receive::{MAX_PARTS, Parsed, parse};

/// `data` as a uuencoded block named `name`, each line ending in CRLF.
fn encoded(name: &str, data: &[u8]) -> String {
    let character = |bits: u8| {
        if bits == 0 {
            '`'
        } else {
            char::from(bits + b' ')
        }
    };
    let mut out = format!("begin 644 {name}\r\n");
    for line in data.chunks(45) {
        out.push(character(u8::try_from(line.len()).unwrap()));
        for group in line.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|at| group.get(at).copied().unwrap_or(0));
            for bits in [
                a >> 2,
                (a << 4 | b >> 4) & 0x3F,
                (b << 2 | c >> 6) & 0x3F,
                c & 0x3F,
            ] {
                out.push(character(bits));
            }
        }
        out.push_str("\r\n");
    }
    out.push_str("`\r\nend\r\n");
    out
}

/// A plain-text message from Shop with the body `body`.
fn eml(body: &str) -> Vec<u8> {
    format!(
        concat!(
            "From: Shop <orders@example.com>\r\n",
            "To: ada@example.com\r\n",
            "Subject: The report\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "{}",
        ),
        body
    )
    .into_bytes()
}

/// Each attachment's name and bytes.
fn files(parsed: &Parsed) -> Vec<(Option<&str>, &[u8])> {
    parsed
        .attachments
        .iter()
        .map(|each| (each.name.as_deref(), each.data.as_slice()))
        .collect()
}

/// A file of 100 bytes that starts as a PDF does, so it spans three data lines.
fn report() -> Vec<u8> {
    let mut data = b"%PDF-1.7\n".to_vec();
    data.extend((0..91).map(|n: u8| n.wrapping_mul(7)));
    data
}

// covers: Core\Mail\Message::text, Core\Mail\Message::attachments
#[test]
fn a_uuencoded_block_becomes_an_attachment_and_leaves_the_text() {
    // The worked example: "Cat" is the one data line `#0V%T`.
    assert_eq!(
        encoded("cat.txt", b"Cat"),
        "begin 644 cat.txt\r\n#0V%T\r\n`\r\nend\r\n"
    );

    let body = format!(
        "The report is below.\r\n{}{}Thanks.\r\n",
        encoded("report.pdf", &report()),
        encoded("../cat.txt", b"Cat"),
    );
    let parsed = parse(&eml(&body));
    assert_eq!(
        files(&parsed),
        [
            (Some("report.pdf"), report().as_slice()),
            (Some("cat.txt"), b"Cat".as_slice()),
        ]
    );
    assert_eq!(parsed.attachments[0].media_type, "application/pdf");
    assert_eq!(parsed.attachments[0].content_id, None);
    assert_eq!(
        parsed.text.as_deref(),
        Some("The report is below.\r\nThanks.\r\n")
    );

    // A body that is one block alone leaves no text.
    let alone = parse(&eml(&encoded("cat.txt", b"Cat")));
    assert_eq!(alone.text, None);
    assert_eq!(files(&alone), [(Some("cat.txt"), b"Cat".as_slice())]);
}

// covers: Core\Mail\Message::text, Core\Mail\Message::attachments
#[test]
fn a_block_with_one_bad_line_stays_text() {
    let good = encoded("cat.txt", b"Cat");
    // `~` is not a uuencode character.
    let bad_character = encoded("bad.txt", b"Cat").replace("#0V%T", "#0V%~");
    // The length character says 45 bytes, and the line has room for 3.
    let too_short = encoded("short.txt", b"Cat").replace("#0V%T", "M0V%T");
    let no_end = "begin 644 open.txt\r\n#0V%T\r\n`\r\n";
    let words = "begin 644 meetings are at nine\r\nsee you there\r\nend\r\n";
    let body = format!("{bad_character}{too_short}{good}{words}{no_end}");
    let parsed = parse(&eml(&body));
    assert_eq!(files(&parsed), [(Some("cat.txt"), b"Cat".as_slice())]);
    let text = parsed.text.unwrap();
    assert_eq!(text, format!("{bad_character}{too_short}{words}{no_end}"));
    assert!(cut("begin 755 run.sh\r\n", MAX_PARTS).is_none());
    assert!(cut("no block here", MAX_PARTS).is_none());
}

// covers: Core\Mail\Message::attachments, Core\Mail\Attachment::bytes
#[test]
fn an_x_uuencode_part_is_decoded() {
    let raw = format!(
        concat!(
            "From: Shop <orders@example.com>\r\n",
            "Subject: The report\r\n",
            "Content-Type: multipart/mixed; boundary=\"b\"\r\n",
            "\r\n",
            "--b\r\n",
            "Content-Type: text/plain\r\n",
            "\r\n",
            "The report is attached.\r\n",
            "--b\r\n",
            "Content-Type: application/pdf\r\n",
            "Content-Disposition: attachment\r\n",
            "Content-Transfer-Encoding: x-uuencode\r\n",
            "\r\n",
            "{}",
            "--b--\r\n",
        ),
        encoded("report.pdf", &report())
    );
    let parsed = parse(raw.as_bytes());
    assert_eq!(files(&parsed), [(Some("report.pdf"), report().as_slice())]);
    assert_eq!(parsed.attachments[0].media_type, "application/pdf");
    assert_eq!(
        parsed.text.as_deref().map(str::trim),
        Some("The report is attached.")
    );
}

/// A line of one byte needs no record of its own, so a text of short lines takes the memory of its
/// copies alone.
#[cfg_attr(miri, ignore = "it reads a megabyte of lines twice")]
#[test]
fn a_text_of_many_short_lines_takes_no_table_of_its_lines() {
    const LIMIT: usize = 4 << 20;
    let body = format!("begin 644 a.txt\n{}", "\n".repeat(1 << 20));
    let raw = eml(&body);
    let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
    ctx.set_memory_limit(LIMIT);
    let parsed = parse(&raw);
    assert!(parsed.attachments.is_empty());
    assert!(decoded(body.as_bytes()).is_none());
    let peak = ctx.memory_peak();
    assert!(
        peak < LIMIT,
        "the request held {peak} bytes for a message of {}",
        raw.len()
    );
    assert!(ctx.memory_breach().is_none());
}

#[test]
fn blocks_past_the_room_left_stay_text() {
    let body = format!("{}{}", encoded("a.txt", b"A"), encoded("b.txt", b"B"));
    let (kept, cut_out) = cut(&body, 1).unwrap();
    assert_eq!(cut_out.len(), 1);
    assert_eq!(kept, encoded("b.txt", b"B"));
    assert!(cut(&body, 0).is_none());
}
