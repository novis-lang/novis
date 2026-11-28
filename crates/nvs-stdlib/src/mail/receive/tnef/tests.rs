//! A `winmail.dat` part: its files, its names, its body, and what a broken one keeps.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::mail::receive::{Parsed, parse};

/// One MAPI property for [`props_of`]: its type, its id and its value as written.
struct Written {
    kind: u16,
    id: u16,
    value: Vec<u8>,
}

/// A `PT_UNICODE` property.
fn unicode(id: u16, text: &str) -> Written {
    let mut value: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    value.extend([0, 0]);
    Written {
        kind: 0x001F,
        id,
        value,
    }
}

/// A `PT_BINARY` property.
fn binary(id: u16, bytes: &[u8]) -> Written {
    Written {
        kind: 0x0102,
        id,
        value: bytes.to_vec(),
    }
}

/// A `PT_LONG` property.
fn long(id: u16, number: i32) -> Written {
    Written {
        kind: 0x0003,
        id,
        value: number.to_le_bytes().to_vec(),
    }
}

/// `list` in TNEF's property framing: a count, then each type, id and value, where a variable
/// value is a count of one, its length and its bytes padded to four.
fn props_of(list: &[Written]) -> Vec<u8> {
    let mut out = u32::try_from(list.len()).unwrap().to_le_bytes().to_vec();
    for each in list {
        out.extend(each.kind.to_le_bytes());
        out.extend(each.id.to_le_bytes());
        if matches!(each.kind, 0x001E | 0x001F | 0x0102 | 0x000D) {
            out.extend(1u32.to_le_bytes());
            out.extend(u32::try_from(each.value.len()).unwrap().to_le_bytes());
        }
        out.extend(&each.value);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// One attribute: its level, its id with its type in the high half, its data and checksum.
fn attribute(level: u8, id: u32, data: &[u8]) -> Vec<u8> {
    let sum = data
        .iter()
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    let mut out = vec![level];
    out.extend(id.to_le_bytes());
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend(data);
    out.extend(sum.to_le_bytes());
    out
}

const MSG_PROPS: u32 = 0x0006_9003;
const OEM_CODEPAGE: u32 = 0x0006_9007;
const REND_DATA: u32 = 0x0006_9002;
const TITLE: u32 = 0x0001_8010;
const DATA: u32 = 0x0006_800F;
const ATTACHMENT: u32 = 0x0006_9005;

/// A TNEF stream: the signature, a key, the OEM code page and `attributes` after them.
fn stream(attributes: &[Vec<u8>]) -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend([0x01, 0x00]);
    let mut page = 1252u32.to_le_bytes().to_vec();
    page.extend(0u32.to_le_bytes());
    out.extend(attribute(1, OEM_CODEPAGE, &page));
    for each in attributes {
        out.extend(each);
    }
    out
}

/// The attributes of one file: its start, its title, its bytes and its MAPI properties.
fn file_of(title: &str, data: &[u8], props: &[Written]) -> Vec<Vec<u8>> {
    let mut title = title.as_bytes().to_vec();
    title.push(0);
    vec![
        attribute(2, REND_DATA, &[0; 14]),
        attribute(2, TITLE, &title),
        attribute(2, DATA, data),
        attribute(2, ATTACHMENT, &props_of(props)),
    ]
}

/// An `.eml` from Shop with the body parts `bodies` (each a type and its text) and the
/// `winmail.dat` part `tnef`.
fn eml(bodies: &[(&str, &str)], tnef: &[u8]) -> Vec<u8> {
    let mut out = String::from(concat!(
        "From: Shop <orders@example.com>\r\n",
        "To: ada@example.com\r\n",
        "Subject: Order 42\r\n",
        "Content-Type: multipart/mixed; boundary=\"b\"\r\n",
        "\r\n",
    ));
    for (kind, body) in bodies {
        out.push_str(&format!(
            "--b\r\nContent-Type: {kind}; charset=utf-8\r\n\r\n{body}\r\n"
        ));
    }
    out.push_str(concat!(
        "--b\r\n",
        "Content-Type: application/ms-tnef; name=\"winmail.dat\"\r\n",
        "Content-Disposition: attachment; filename=\"winmail.dat\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
    ));
    out.push_str(&STANDARD.encode(tnef));
    out.push_str("\r\n--b--\r\n");
    out.into_bytes()
}

/// Each attachment's name and bytes.
fn files(parsed: &Parsed) -> Vec<(Option<&str>, &[u8])> {
    parsed
        .attachments
        .iter()
        .map(|each| (each.name.as_deref(), each.data.as_slice()))
        .collect()
}

/// Two files, as Outlook writes them.
fn two_files() -> Vec<Vec<u8>> {
    let mut out = file_of("INVOICE.PDF", b"%PDF-1.7\n", &[long(0x3705, 1)]);
    out.extend(file_of("NOTES.TXT", b"Ships today.", &[long(0x3705, 1)]));
    out
}

// covers: Core\Mail\Message::parse, Core\Mail\Message::attachments
#[test]
fn winmail_dat_is_replaced_by_the_files_inside_it() {
    let parsed = parse(&eml(
        &[("text/plain", "Your order.")],
        &stream(&two_files()),
    ));
    assert_eq!(
        files(&parsed),
        [
            (Some("INVOICE.PDF"), b"%PDF-1.7\n".as_slice()),
            (Some("NOTES.TXT"), b"Ships today.".as_slice()),
        ]
    );
    assert_eq!(parsed.attachments[0].media_type, "application/pdf");
    assert_eq!(parsed.text.as_deref(), Some("Your order."));
    assert_eq!(parsed.subject, "Order 42");
}

// covers: Core\Mail\Message::attachments, Core\Mail\Attachment::name
#[test]
fn a_tnef_long_file_name_wins_over_the_short_title() {
    let long_named = file_of(
        "QUARTE~1.PDF",
        b"%PDF-1.7\n",
        &[
            long(0x3705, 1),
            unicode(0x3707, "Quarterly report.pdf"),
            unicode(0x370E, "application/pdf"),
            unicode(0x3712, "<chart@example.com>"),
        ],
    );
    let parsed = parse(&eml(
        &[("text/plain", "See the report.")],
        &stream(&long_named),
    ));
    assert_eq!(
        files(&parsed),
        [(Some("Quarterly report.pdf"), b"%PDF-1.7\n".as_slice())]
    );
    assert_eq!(
        parsed.attachments[0].content_id.as_deref(),
        Some("chart@example.com")
    );
}

// covers: Core\Mail\Message::html, Core\Mail\Message::text
#[test]
fn a_tnef_body_fills_html_only_when_the_mime_message_has_none() {
    let mut attributes = vec![attribute(
        1,
        MSG_PROPS,
        &props_of(&[
            binary(0x1013, b"<p>Your <b>order</b>.</p>"),
            unicode(0x1000, "TNEF text."),
        ]),
    )];
    attributes.extend(two_files());
    let tnef = stream(&attributes);

    let text_only = parse(&eml(&[("text/plain", "Your order.")], &tnef));
    assert_eq!(text_only.html.as_deref(), Some("<p>Your <b>order</b>.</p>"));
    assert_eq!(text_only.text.as_deref(), Some("Your order."));
    assert_eq!(text_only.attachments.len(), 2);

    let with_html = parse(&eml(
        &[("text/plain", "Your order."), ("text/html", "<p>MIME</p>")],
        &tnef,
    ));
    assert_eq!(with_html.html.as_deref(), Some("<p>MIME</p>"));

    let neither = read(&tnef).unwrap();
    assert_eq!(neither.text.as_deref(), Some("TNEF text."));
}

// covers: Core\Mail\Message::attachments
#[test]
fn a_tnef_attribute_with_a_bad_checksum_is_skipped() {
    let mut attributes = two_files();
    // The second file's bytes: the last two bytes of the attribute are its checksum.
    let data = &mut attributes[6];
    let end = data.len();
    data[end - 1] ^= 0xFF;
    let parsed = parse(&eml(&[("text/plain", "Your order.")], &stream(&attributes)));
    assert_eq!(
        files(&parsed),
        [(Some("INVOICE.PDF"), b"%PDF-1.7\n".as_slice())]
    );
}

// covers: Core\Mail\Message::attachments
#[test]
fn a_tnef_length_past_the_input_keeps_winmail_dat_as_it_was() {
    let whole = stream(&two_files());
    let cut = &whole[..whole.len() - 5];
    let parsed = parse(&eml(&[("text/plain", "Your order.")], cut));
    assert_eq!(files(&parsed), [(Some("winmail.dat"), cut)]);
    assert_eq!(parsed.attachments[0].media_type, "application/ms-tnef");
    assert_eq!(read(cut), None);
}

// covers: Core\Mail\Message::attachments
#[test]
fn a_tnef_message_inside_tnef_is_left_out() {
    let mut object = vec![0u8; 16];
    object.extend(b"an embedded message");
    let mut attributes = file_of(
        "FORWARD.MSG",
        &[],
        &[
            long(0x3705, 5),
            Written {
                kind: 0x000D,
                id: 0x3701,
                value: object,
            },
        ],
    );
    // An embedded message has no `attAttachData`.
    attributes.remove(2);
    attributes.extend(file_of("NOTES.TXT", b"Ships today.", &[long(0x3705, 1)]));
    let parsed = parse(&eml(&[("text/plain", "Your order.")], &stream(&attributes)));
    assert_eq!(
        files(&parsed),
        [(Some("NOTES.TXT"), b"Ships today.".as_slice())]
    );
}
