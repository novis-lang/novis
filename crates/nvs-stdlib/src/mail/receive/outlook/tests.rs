//! The MAPI reader: property streams in both string forms, code pages, values in their own
//! streams, compressed RTF and the HTML inside it, and a stream that declares more than the input.
//!
//! [`Fixture`] writes a `.msg` from a list of properties, recipients, attachments and embedded
//! messages, in the Unicode or the ANSI form, so no file from a real mailbox enters the tree.

use std::io::{Cursor, Write};
use std::path::Path;

use super::rtf::{decompress, html_of};
use super::*;

/// A property value as the fixture writes it.
#[derive(Clone)]
pub(super) enum Written {
    /// Text, as `PT_UNICODE`, or as windows-1252 `PT_STRING8` in an ANSI fixture.
    Text(String),
    /// `PT_STRING8` bytes, whatever the fixture's form.
    Ansi(Vec<u8>),
    Binary(Vec<u8>),
    Long(i32),
    Bool(bool),
    /// A FILETIME.
    Time(u64),
}

/// One object's properties, by id.
pub(super) type Written16 = Vec<(u16, Written)>;

/// A `.msg` file to write: the message's properties, its recipients, its attachments, and the
/// messages embedded in it, which follow the attachments as attachments by method 5.
#[derive(Default)]
pub(super) struct Fixture {
    /// Text is written as `PT_STRING8` in windows-1252.
    pub ansi: bool,
    pub props: Written16,
    pub recipients: Vec<Written16>,
    pub attachments: Vec<Written16>,
    pub messages: Vec<Fixture>,
}

/// The stream the root's named property mapping is checked by.
const NAMEID_STREAM: &str = "/__nameid_version1.0/__substg1.0_00020102";

impl Fixture {
    /// The fixture as the bytes of a compound file, with a named property mapping at the root.
    pub(super) fn build(&self) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        file.create_storage("/__nameid_version1.0").unwrap();
        file.create_stream(NAMEID_STREAM)
            .unwrap()
            .write_all(&[7; 16])
            .unwrap();
        self.write(&mut file, Path::new("/"), true);
        file.flush().unwrap();
        file.into_inner().into_inner()
    }

    /// The message written at `path`: with the 32-byte header of a root message, or the 24-byte
    /// header of an embedded one.
    fn write(&self, file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>, path: &Path, root: bool) {
        let attachments = self.attachments.len() + self.messages.len();
        let mut header = vec![0u8; 8];
        for _ in 0..2 {
            for count in [self.recipients.len(), attachments] {
                header.extend_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
            }
        }
        if root {
            header.extend_from_slice(&[0; 8]);
        }
        write_props(file, path, header, &self.props, self.ansi);
        let objects = [
            ("__recip_version1.0_#", &self.recipients),
            ("__attach_version1.0_#", &self.attachments),
        ];
        for (prefix, list) in objects {
            for (n, props) in list.iter().enumerate() {
                let storage = path.join(format!("{prefix}{n:08X}"));
                file.create_storage(&storage).unwrap();
                write_props(file, &storage, vec![0; 8], props, self.ansi);
            }
        }
        for (n, message) in self.messages.iter().enumerate() {
            let number = self.attachments.len() + n;
            let storage = path.join(format!("__attach_version1.0_#{number:08X}"));
            file.create_storage(&storage).unwrap();
            let props = [(0x3705, Written::Long(5))];
            write_props(file, &storage, vec![0; 8], &props, self.ansi);
            let inner = storage.join("__substg1.0_3701000D");
            file.create_storage(&inner).unwrap();
            message.write(file, &inner, false);
        }
    }
}

/// `props` written as the property stream of `path`, after `header`, each value larger than 8
/// bytes in its own stream.
fn write_props(
    file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>,
    path: &Path,
    mut stream: Vec<u8>,
    props: &[(u16, Written)],
    ansi: bool,
) {
    for (id, written) in props {
        let (kind, data, inline): (u16, Option<Vec<u8>>, [u8; 8]) = match written {
            Written::Text(text) if ansi => {
                let mut bytes = encoding_rs::WINDOWS_1252.encode(text).0.into_owned();
                bytes.push(0);
                (PT_STRING8, Some(bytes), [0; 8])
            }
            Written::Text(text) => {
                let mut bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                bytes.extend_from_slice(&[0, 0]);
                (PT_UNICODE, Some(bytes), [0; 8])
            }
            Written::Ansi(bytes) => {
                let mut bytes = bytes.clone();
                bytes.push(0);
                (PT_STRING8, Some(bytes), [0; 8])
            }
            Written::Binary(bytes) => (PT_BINARY, Some(bytes.clone()), [0; 8]),
            Written::Long(number) => {
                let mut inline = [0; 8];
                inline[..4].copy_from_slice(&number.to_le_bytes());
                (PT_LONG, None, inline)
            }
            Written::Bool(flag) => {
                let mut inline = [0; 8];
                inline[0] = u8::from(*flag);
                (PT_BOOLEAN, None, inline)
            }
            Written::Time(ticks) => (PT_SYSTIME, None, ticks.to_le_bytes()),
        };
        stream.extend_from_slice(&kind.to_le_bytes());
        stream.extend_from_slice(&id.to_le_bytes());
        stream.extend_from_slice(&6u32.to_le_bytes());
        match data {
            Some(bytes) => {
                stream.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
                stream.extend_from_slice(&[0; 4]);
                let name = path.join(format!("__substg1.0_{id:04X}{kind:04X}"));
                file.create_stream(name).unwrap().write_all(&bytes).unwrap();
            }
            None => stream.extend_from_slice(&inline),
        }
    }
    let name = path.join("__properties_version1.0");
    file.create_stream(name)
        .unwrap()
        .write_all(&stream)
        .unwrap();
}

fn text(value: &str) -> Written {
    Written::Text(value.to_owned())
}

/// A message with a subject, a body, one recipient and one attachment, in either form.
fn sample(ansi: bool) -> Fixture {
    Fixture {
        ansi,
        props: vec![
            (0x0037, text("Grüße from Shop")),
            (0x1000, text("Your order ships today.")),
        ],
        recipients: vec![vec![
            (0x3001, text("Ada Lovelace")),
            (0x0C15, Written::Long(1)),
        ]],
        attachments: vec![vec![
            (0x3707, text("Bestätigung.pdf")),
            (0x3705, Written::Long(1)),
        ]],
        ..Fixture::default()
    }
}

#[test]
fn a_unicode_and_an_ansi_property_stream_read_the_same_text() {
    let unicode = message_of(&sample(false).build()).unwrap();
    let ansi = message_of(&sample(true).build()).unwrap();
    for message in [&unicode, &ansi] {
        let encoding = message.encoding();
        assert_eq!(
            message.props.text(0x0037, encoding).as_deref(),
            Some("Grüße from Shop")
        );
        assert_eq!(
            message.props.text(0x1000, encoding).as_deref(),
            Some("Your order ships today.")
        );
        assert_eq!(message.recipients.len(), 1);
        assert_eq!(
            message.recipients[0].text(0x3001, encoding).as_deref(),
            Some("Ada Lovelace")
        );
        assert_eq!(message.recipients[0].long(0x0C15), Some(1));
        assert_eq!(message.attachments.len(), 1);
        let attachment = &message.attachments[0].props;
        assert_eq!(
            attachment.text(0x3707, encoding).as_deref(),
            Some("Bestätigung.pdf")
        );
    }
    assert!(matches!(unicode.props.get(0x0037), Some(Prop::Text(_))));
    assert!(matches!(ansi.props.get(0x0037), Some(Prop::Ansi(_))));
}

#[test]
fn an_ansi_string_is_decoded_with_the_internet_code_page_then_the_message_code_page() {
    let subject_of = |pages: &[(u16, i32)]| {
        let mut props = vec![(0x0037, Written::Ansi(vec![0xC4]))];
        props.extend(pages.iter().map(|&(id, page)| (id, Written::Long(page))));
        let message = message_of(
            &Fixture {
                props,
                ..Fixture::default()
            }
            .build(),
        )
        .unwrap();
        message.props.text(0x0037, message.encoding()).unwrap()
    };
    assert_eq!(
        subject_of(&[(INTERNET_CODEPAGE, 1251), (MESSAGE_CODEPAGE, 1253)]),
        "Д"
    );
    assert_eq!(subject_of(&[(MESSAGE_CODEPAGE, 1253)]), "Δ");
    assert_eq!(
        subject_of(&[(INTERNET_CODEPAGE, 99_999), (MESSAGE_CODEPAGE, 1253)]),
        "Δ"
    );
    assert_eq!(subject_of(&[]), "Ä");
}

#[test]
fn a_property_larger_than_eight_bytes_is_read_from_its_own_stream() {
    let large: Vec<u8> = (0..5_000u32).map(|n| (n % 251) as u8).collect();
    let unix = 1_793_711_109_i64;
    let ticks = u64::try_from((unix + 11_644_473_600) * 10_000_000).unwrap();
    let fixture = Fixture {
        props: vec![
            (0x1013, Written::Binary(large.clone())),
            (0x0FFF, Written::Binary(vec![1, 2, 3, 4, 5, 6, 7, 8, 9])),
            (0x0E07, Written::Long(-7)),
            (0x0E1B, Written::Bool(true)),
            (0x0039, Written::Time(ticks)),
        ],
        ..Fixture::default()
    };
    let message = message_of(&fixture.build()).unwrap();
    assert_eq!(message.props.binary(0x1013), Some(large.as_slice()));
    assert_eq!(
        message.props.binary(0x0FFF),
        Some(&[1, 2, 3, 4, 5, 6, 7, 8, 9][..])
    );
    assert_eq!(message.props.long(0x0E07), Some(-7));
    assert_eq!(message.props.boolean(0x0E1B), Some(true));
    assert_eq!(message.props.time(0x0039), Some(unix));
    assert_eq!(message.props.len(), 5);
}

/// A property list may name one stream many times. All reads of one file together give at most
/// [`MAX_REREAD`] times the input, and a normal message is far below that.
#[test]
fn a_stream_named_many_times_is_read_within_a_bound() {
    // Under Miri the stream and what is left to read are an eighth of the size. In both runs the
    // reads that are asked for add up to several times the bound.
    const PART: u64 = if cfg!(miri) { 8 } else { 1 };
    const STREAM: usize = if cfg!(miri) { 8 << 10 } else { 64 << 10 };
    const READS: usize = if cfg!(miri) { 40 } else { 1_000 };
    let mut fixture = sample(false);
    fixture
        .props
        .push((0x1013, Written::Binary(vec![b'a'; STREAM])));
    let raw = fixture.build();
    let bound = u64::try_from(raw.len()).unwrap() * MAX_REREAD;

    let mut file = Compound::open(&raw).unwrap();
    let message = file.message_at(Path::new("/"), 32);
    assert_eq!(message.recipients.len(), 1);
    assert_eq!(message.attachments.len(), 1);
    assert!(file.left > bound / 2, "{} of {bound} left", file.left);

    let mut file = Compound::open(&raw).unwrap();
    let bound = bound / PART;
    file.left /= PART;
    let read: usize = (0..READS)
        .filter_map(|_| file.stream(Path::new("/__substg1.0_10130102")))
        .map(|bytes| bytes.len())
        .sum();
    let read = u64::try_from(read).unwrap();
    assert!(u64::try_from(STREAM * READS).unwrap() > 2 * bound);
    assert!(
        read > 0 && read <= bound,
        "{read} bytes for a bound of {bound}"
    );
}

/// A lookup of a name that the file does not have takes from the same bound, so a file cannot make
/// the reader look for missing streams without end.
#[test]
fn a_missing_stream_takes_from_the_bound_of_all_reads() {
    let raw = sample(false).build();
    let mut file = Compound::open(&raw).unwrap();
    let before = file.left;
    assert_eq!(file.stream(Path::new("/__substg1.0_7FFF0102")), None);
    assert_eq!(file.left, before - LOOKUP_COST);
    file.left = LOOKUP_COST - 1;
    assert_eq!(file.stream(Path::new(PROPERTIES)), None);
}

#[test]
fn a_declared_stream_size_past_the_input_reads_no_further_than_the_input() {
    let subject = "Shop ".repeat(1_000);
    let fixture = Fixture {
        props: vec![
            (0x0037, Written::Text(subject.clone())),
            (0x0E07, Written::Long(42)),
        ],
        ..Fixture::default()
    };
    let mut raw = fixture.build();
    assert_eq!(
        message_of(&raw)
            .unwrap()
            .props
            .text(0x0037, encoding_rs::UTF_8),
        Some(subject)
    );
    let name: Vec<u8> = "__substg1.0_0037001F"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let entry = raw
        .windows(name.len())
        .position(|window| window == name)
        .unwrap();
    let declared = u64::try_from(raw.len()).unwrap() * 4;
    raw[entry + 120..entry + 128].copy_from_slice(&declared.to_le_bytes());
    let mut file = Compound::open(&raw).unwrap();
    assert_eq!(file.stream(Path::new("/__substg1.0_0037001F")), None);
    let message = file.message_at(Path::new("/"), 32);
    assert_eq!(message.props.get(0x0037), None);
    assert_eq!(message.props.long(0x0E07), Some(42));
}

#[test]
fn a_compound_file_signature_alone_is_not_a_message() {
    assert_eq!(message_of(&SIGNATURE), None);
    assert_eq!(message_of(b"From: shop@example.com\r\n\r\nHello"), None);
    assert_eq!(value(PT_LONG, &[1, 2]), None);
}

/// [MS-OXRTFCP] § 3.1.1: a stream whose tokens all read from the preset dictionary or literals.
const SIMPLE: &[u8] = &[
    0x2d, 0x00, 0x00, 0x00, 0x2b, 0x00, 0x00, 0x00, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7, 0xa7,
    0x03, 0x00, 0x0a, 0x00, 0x72, 0x63, 0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a, 0xf3, 0x20,
    0x68, 0x65, 0x6c, 0x09, 0x00, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64, 0x7d, 0x0a, 0x80, 0x0f,
    0xa0,
];

/// [MS-OXRTFCP] § 3.1.2: a token whose copy runs over the write position.
const CROSSING: &[u8] = &[
    0x1a, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x00, 0x4c, 0x5a, 0x46, 0x75, 0xe2, 0xd4, 0x4b, 0x51,
    0x41, 0x00, 0x04, 0x20, 0x57, 0x58, 0x59, 0x5a, 0x0d, 0x6e, 0x7d, 0x01, 0x0e, 0xb0,
];

/// `rtf` stored as an uncompressed `MELA` stream.
fn stored(rtf: &[u8]) -> Vec<u8> {
    let mut stream = Vec::new();
    stream.extend_from_slice(&u32::try_from(rtf.len() + 12).unwrap().to_le_bytes());
    stream.extend_from_slice(&u32::try_from(rtf.len()).unwrap().to_le_bytes());
    stream.extend_from_slice(b"MELA");
    stream.extend_from_slice(&[0; 4]);
    stream.extend_from_slice(rtf);
    stream
}

#[test]
fn compressed_rtf_matches_the_spec_examples() {
    assert_eq!(
        decompress(SIMPLE).as_deref(),
        Some(&b"{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n"[..])
    );
    assert_eq!(
        decompress(CROSSING).as_deref(),
        Some(&b"{\\rtf1 WXYZWXYZWXYZWXYZWXYZ}"[..])
    );
    assert_eq!(
        decompress(&stored(b"{\\rtf1 plain}")).as_deref(),
        Some(&b"{\\rtf1 plain}"[..])
    );
}

#[test]
fn compressed_rtf_with_a_bad_crc_or_a_lying_raw_size_gives_no_body() {
    let mut bad_crc = SIMPLE.to_vec();
    bad_crc[12] ^= 0xFF;
    assert_eq!(decompress(&bad_crc), None);
    let mut lying_raw = SIMPLE.to_vec();
    lying_raw[4..8].copy_from_slice(&(45u32 * 9 + 1).to_le_bytes());
    assert_eq!(decompress(&lying_raw), None);
    let mut lying_comp = SIMPLE.to_vec();
    lying_comp[0..4].copy_from_slice(&1_000u32.to_le_bytes());
    assert_eq!(decompress(&lying_comp), None);
    let mut short_raw = SIMPLE.to_vec();
    short_raw[4..8].copy_from_slice(&5u32.to_le_bytes());
    assert_eq!(decompress(&short_raw).as_deref(), Some(&b"{\\rtf"[..]));
    assert_eq!(decompress(&SIMPLE[..10]), None);
}

#[test]
fn encapsulated_html_is_taken_out_of_rtf() {
    let rtf = concat!(
        r"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0{\fonttbl{\f0\fswiss Arial;}}",
        r"{\*\htmltag19 <html>}{\*\htmltag50 <body>}",
        r"\htmlrtf {\pard\plain RTF only\par}\htmlrtf0 Gr\'fc\'dfe\par",
        r"{\*\htmltag84 &lt;}\htmlrtf\tab\htmlrtf0 caf\u233?{\*\htmltag84 <br>}\tab x",
        r#"{\*\mhtmltag84 <img src="cid:a">}{\*\htmltag84 <img src="a.png">}"#,
        r"{\*\htmltag58 </body>}{\*\htmltag27 </html>}}",
    );
    let html = decompress(&stored(rtf.as_bytes())).and_then(|rtf| html_of(&rtf));
    assert_eq!(
        html.as_deref(),
        Some("<html><body>Grüße\r\n&lt;café<br>\tx<img src=\"a.png\"></body></html>")
    );
    let euro = format!("\\u{}?", 0x20AC);
    let cyrillic = format!(r"{{\rtf1\ansi\ansicpg1251\fromhtml1 {{\*\htmltag <p>}}\'c4{euro}}}");
    let cyrillic = html_of(cyrillic.as_bytes());
    assert_eq!(cyrillic.as_deref(), Some("<p>Д€"));
}

/// `fixture` read by `parse`, as a program's `Core\Mail\Message::parse` reads it.
fn parsed_of(fixture: &Fixture) -> crate::mail::receive::Parsed {
    crate::mail::receive::parse(&fixture.build())
}

/// The addresses of `list`, in order.
fn addresses(list: &[crate::mail::receive::Mailbox]) -> Vec<&str> {
    list.iter()
        .map(|mailbox| mailbox.address.as_str())
        .collect()
}

/// A recipient of type `kind` (1 is `To`, 2 is `Cc`, 3 is `Bcc`) with a display name and an
/// SMTP address.
fn recipient(kind: i32, name: &str, address: &str) -> Written16 {
    vec![
        (0x0C15, Written::Long(kind)),
        (0x3001, text(name)),
        (0x39FE, text(address)),
    ]
}

/// `unix` as a FILETIME.
fn filetime(unix: i64) -> Written {
    Written::Time(u64::try_from((unix + 11_644_473_600) * 10_000_000).unwrap())
}

#[test]
fn a_received_msg_reads_its_transport_headers_first() {
    let headers = concat!(
        "From: Shop <orders@example.com>\r\n",
        "To: Ada <ada@example.com>, bob@example.com\r\n",
        "Subject: =?UTF-8?Q?Gr=C3=BC=C3=9Fe?=\r\n",
        "Date: Tue, 3 Nov 2026 10:00:00 +0100\r\n",
        "Message-ID: <1f2e@example.com>\r\n",
        "In-Reply-To: <0a0b@example.com>\r\n",
        "X-Shop: one\r\n",
    );
    for ansi in [false, true] {
        let fixture = Fixture {
            ansi,
            props: vec![
                (0x007D, text(headers)),
                (0x0037, text("The MAPI subject")),
                (0x1035, text("<mapi@example.com>")),
                (0x5D02, text("mapi@example.com")),
                (0x0039, filetime(1_700_000_000)),
                (0x1000, text("Hello Ada.")),
            ],
            recipients: vec![recipient(1, "Carol", "carol@example.com")],
            ..Fixture::default()
        };
        let parsed = parsed_of(&fixture);
        assert_eq!(parsed.subject, "Grüße");
        assert_eq!(parsed.message_id.as_deref(), Some("1f2e@example.com"));
        assert_eq!(parsed.in_reply_to.as_deref(), Some("0a0b@example.com"));
        assert_eq!(
            parsed.from.as_ref().map(|from| from.address.as_str()),
            Some("orders@example.com")
        );
        assert_eq!(
            parsed.from.as_ref().map(|from| from.name.as_str()),
            Some("Shop")
        );
        assert_eq!(
            addresses(&parsed.to),
            ["ada@example.com", "bob@example.com"]
        );
        let (at, offset) = parsed.date.unwrap();
        assert_eq!(
            (at.year, at.month, at.day, at.hour, offset),
            (2026, 11, 3, 10, 3600)
        );
        assert!(
            parsed
                .headers
                .contains(&("x-shop".to_owned(), "one".to_owned()))
        );
        assert_eq!(parsed.text.as_deref(), Some("Hello Ada."));
        assert_eq!(
            parsed.classified.kind,
            crate::mail::receive::classify::Kind::Reply
        );
        assert_eq!(
            parsed.classified.answers.as_deref(),
            Some("0a0b@example.com")
        );
        assert_eq!(parsed.classified.report, None);
    }
}

#[test]
fn a_draft_msg_reads_its_recipient_table_and_has_no_date() {
    let fixture = Fixture {
        props: vec![
            (0x0037, text("Your order")),
            (0x1035, text("<draft@example.com>")),
            (0x1042, text("<asked@example.com>")),
            (0x1039, text("<first@example.com> <asked@example.com>")),
            (0x5D02, text("orders@example.com")),
            (0x0042, text("Shop")),
        ],
        recipients: vec![
            recipient(1, "Ada", "ada@example.com"),
            recipient(2, "Bob", "bob@example.com"),
            recipient(3, "Hidden", "hidden@example.com"),
            recipient(0x1000_0001, "Carol", "carol@example.com"),
        ],
        ..Fixture::default()
    };
    let parsed = parsed_of(&fixture);
    assert_eq!(parsed.subject, "Your order");
    assert_eq!(parsed.message_id.as_deref(), Some("draft@example.com"));
    assert_eq!(parsed.in_reply_to.as_deref(), Some("asked@example.com"));
    assert_eq!(
        parsed.references,
        ["first@example.com", "asked@example.com"]
    );
    assert_eq!(
        parsed.from.as_ref().map(|from| from.name.as_str()),
        Some("Shop")
    );
    assert_eq!(
        addresses(&parsed.to),
        ["ada@example.com", "carol@example.com"]
    );
    assert_eq!(parsed.to[0].name, "Ada");
    assert_eq!(addresses(&parsed.cc), ["bob@example.com"]);
    assert_eq!(parsed.date, None);
    assert!(parsed.headers.is_empty());
    assert!(parsed.reply_to.is_empty());
    assert_eq!(
        parsed.classified.kind,
        crate::mail::receive::classify::Kind::Reply
    );
}

#[test]
fn the_date_is_the_submit_time_then_the_delivery_time() {
    let mut sent = Fixture {
        props: vec![(0x0E06, filetime(1_793_711_109))],
        ..Fixture::default()
    };
    let (at, offset) = parsed_of(&sent).date.unwrap();
    assert_eq!((at.year, at.month, at.day, offset), (2026, 11, 3, 0));
    sent.props.push((0x0039, filetime(1_700_000_000)));
    let (at, _) = parsed_of(&sent).date.unwrap();
    assert_eq!((at.year, at.month, at.day), (2023, 11, 14));
}

#[test]
fn an_exchange_sender_is_read_by_its_smtp_address() {
    let fixture = Fixture {
        props: vec![
            (0x0064, text("EX")),
            (0x0065, text("/O=SHOP/OU=FIRST/CN=RECIPIENTS/CN=ADA")),
            (0x0C1E, text("EX")),
            (0x0C1F, text("/O=SHOP/OU=FIRST/CN=RECIPIENTS/CN=ADA")),
            (0x5D01, text("ada@example.com")),
            (0x0C1A, text("Ada")),
        ],
        recipients: vec![vec![
            (0x0C15, Written::Long(1)),
            (0x3002, text("EX")),
            (0x3003, text("/O=SHOP/CN=BOB")),
            (0x39FE, text("bob@example.com")),
        ]],
        ..Fixture::default()
    };
    let parsed = parsed_of(&fixture);
    let from = parsed.from.unwrap();
    assert_eq!(
        (from.address.as_str(), from.name.as_str()),
        ("ada@example.com", "Ada")
    );
    assert_eq!(addresses(&parsed.to), ["bob@example.com"]);

    let smtp = Fixture {
        props: vec![(0x0064, text("SMTP")), (0x0065, text("shop@example.com"))],
        recipients: vec![vec![
            (0x0C15, Written::Long(2)),
            (0x3002, text("smtp")),
            (0x3003, text("carol@example.com")),
        ]],
        ..Fixture::default()
    };
    let parsed = parsed_of(&smtp);
    assert_eq!(
        parsed.from.map(|from| from.address),
        Some("shop@example.com".to_owned())
    );
    assert_eq!(addresses(&parsed.cc), ["carol@example.com"]);
}

#[test]
fn an_exchange_sender_with_no_smtp_address_is_null() {
    let fixture = Fixture {
        props: vec![
            (0x0064, text("EX")),
            (0x0065, text("/O=SHOP/OU=FIRST/CN=RECIPIENTS/CN=ADA")),
            (0x0042, text("Ada")),
        ],
        recipients: vec![
            vec![
                (0x0C15, Written::Long(1)),
                (0x3002, text("EX")),
                (0x3003, text("/O=SHOP/CN=BOB")),
            ],
            recipient(1, "Carol", "carol@example.com"),
        ],
        ..Fixture::default()
    };
    let parsed = parsed_of(&fixture);
    assert_eq!(parsed.from, None);
    assert_eq!(addresses(&parsed.to), ["carol@example.com"]);
}

#[test]
fn the_body_is_html_then_rtf_html_then_text() {
    let rtf = stored(br"{\rtf1\ansi\fromhtml1 {\*\htmltag <p>}from rtf{\*\htmltag </p>}}");
    let body = |props: Written16| {
        parsed_of(&Fixture {
            props,
            ..Fixture::default()
        })
    };

    let all = body(vec![
        (0x1013, Written::Binary(b"<p>from html</p>".to_vec())),
        (0x1009, Written::Binary(rtf.clone())),
        (0x1000, text("plain")),
    ]);
    assert_eq!(all.html.as_deref(), Some("<p>from html</p>"));
    assert_eq!(all.text.as_deref(), Some("plain"));

    let ansi_html = body(vec![
        (0x1013, Written::Binary(vec![b'<', b'p', b'>', 0xC4])),
        (0x3FDE, Written::Long(1251)),
    ]);
    assert_eq!(ansi_html.html.as_deref(), Some("<p>Д"));

    let from_rtf = body(vec![
        (0x1009, Written::Binary(rtf)),
        (0x1000, text("plain")),
    ]);
    assert_eq!(from_rtf.html.as_deref(), Some("<p>from rtf</p>"));
    assert_eq!(from_rtf.text.as_deref(), Some("plain"));

    let plain_rtf = body(vec![
        (0x1009, Written::Binary(SIMPLE.to_vec())),
        (0x1000, text("plain")),
    ]);
    assert_eq!(plain_rtf.html, None);
    assert_eq!(plain_rtf.text.as_deref(), Some("plain"));

    let nothing = body(vec![(0x0037, text("Empty"))]);
    assert_eq!((nothing.html, nothing.text), (None, None));
}

#[test]
fn attachments_by_value_keep_name_type_and_content_id() {
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    let fixture = Fixture {
        attachments: vec![
            vec![
                (0x3705, Written::Long(1)),
                (0x3701, Written::Binary(png.clone())),
                (0x3704, text("LOGO~1.PNG")),
                (0x3707, text("logo.png")),
                (0x370E, text("Image/PNG")),
                (0x3712, text("<logo@example.com>")),
                (0x7FFE, Written::Bool(true)),
            ],
            vec![
                (0x3705, Written::Long(1)),
                (0x3701, Written::Binary(b"%PDF-1.7\n".to_vec())),
                (0x3704, text("..\\..\\invoice\u{7}.pdf")),
            ],
            vec![(0x3705, Written::Long(1)), (0x3707, text("no-data.txt"))],
        ],
        ..Fixture::default()
    };
    let parsed = parsed_of(&fixture);
    assert_eq!(parsed.attachments.len(), 2);
    let logo = &parsed.attachments[0];
    assert_eq!(logo.name.as_deref(), Some("logo.png"));
    assert_eq!(logo.media_type, "image/png");
    assert_eq!(logo.content_id.as_deref(), Some("logo@example.com"));
    assert_eq!(logo.data, png);
    let invoice = &parsed.attachments[1];
    assert_eq!(invoice.name.as_deref(), Some("invoice.pdf"));
    assert_eq!(invoice.media_type, "application/pdf");
    assert_eq!(invoice.content_id, None);
}

#[test]
fn an_attachment_by_reference_or_ole_is_left_out() {
    let attachment = |method: i32| {
        vec![
            (0x3705, Written::Long(method)),
            (0x3701, Written::Binary(b"data".to_vec())),
            (0x3707, text(&format!("file-{method}.txt"))),
        ]
    };
    let fixture = Fixture {
        attachments: [2, 4, 7, 6, 1].into_iter().map(attachment).collect(),
        ..Fixture::default()
    };
    let parsed = parsed_of(&fixture);
    let names: Vec<_> = parsed
        .attachments
        .iter()
        .map(|a| a.name.as_deref())
        .collect();
    assert_eq!(names, [Some("file-1.txt")]);
}

#[test]
fn a_compound_file_that_is_not_a_message_is_an_empty_message() {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/WordDocument")
        .unwrap()
        .write_all(b"not a message")
        .unwrap();
    file.flush().unwrap();
    let document = file.into_inner().into_inner();
    let empty = crate::mail::receive::Parsed::default();
    assert_eq!(crate::mail::receive::parse(&document), empty);
    assert_eq!(crate::mail::receive::parse(&SIGNATURE), empty);
    let mut broken = sample(false).build();
    broken.truncate(600);
    assert_eq!(crate::mail::receive::parse(&broken), empty);
}

/// The attachments of `parsed` that are `.msg` files.
fn messages(parsed: &crate::mail::receive::Parsed) -> Vec<&crate::mail::receive::Received> {
    parsed
        .attachments
        .iter()
        .filter(|attachment| attachment.media_type == "application/vnd.ms-outlook")
        .collect()
}

/// An order message from Shop, with a recipient and an invoice, in either form.
fn order(ansi: bool) -> Fixture {
    Fixture {
        ansi,
        props: vec![
            (0x0037, text("Order 42: Bestätigung")),
            (0x1000, text("Your order ships today.")),
            (0x5D02, text("orders@example.com")),
        ],
        recipients: vec![recipient(1, "Ada", "ada@example.com")],
        attachments: vec![vec![
            (0x3705, Written::Long(1)),
            (0x3701, Written::Binary(b"%PDF-1.7\n".to_vec())),
            (0x3707, text("invoice.pdf")),
        ]],
        ..Fixture::default()
    }
}

#[cfg_attr(
    miri,
    ignore = "builds and parses five messages, and Miri runs one for minutes"
)]
#[test]
fn an_embedded_message_is_a_msg_attachment_that_parses_again() {
    for ansi in [false, true] {
        let fixture = Fixture {
            props: vec![(0x0037, text("Fwd: Order 42"))],
            attachments: vec![vec![
                (0x3705, Written::Long(1)),
                (0x3701, Written::Binary(b"note".to_vec())),
                (0x3707, text("note.txt")),
            ]],
            messages: vec![order(ansi)],
            ..Fixture::default()
        };
        let parsed = parsed_of(&fixture);
        assert_eq!(parsed.attachments.len(), 2);
        let embedded = messages(&parsed);
        assert_eq!(embedded.len(), 1);
        assert_eq!(
            embedded[0].name.as_deref(),
            Some("Order 42: Bestätigung.msg")
        );
        assert!(embedded[0].data.starts_with(&SIGNATURE));
        let file = cfb::CompoundFile::open(Cursor::new(&embedded[0].data)).unwrap();
        assert!(file.is_stream(NAMEID_STREAM));
        let inner = crate::mail::receive::parse(&embedded[0].data);
        assert_eq!(inner.subject, "Order 42: Bestätigung");
        assert_eq!(inner.text.as_deref(), Some("Your order ships today."));
        assert_eq!(
            inner.from.as_ref().map(|from| from.address.as_str()),
            Some("orders@example.com")
        );
        assert_eq!(addresses(&inner.to), ["ada@example.com"]);
        let names: Vec<_> = inner
            .attachments
            .iter()
            .map(|a| a.name.as_deref())
            .collect();
        assert_eq!(names, [Some("invoice.pdf")]);
    }
    let untitled = Fixture {
        messages: vec![Fixture::default()],
        ..Fixture::default()
    };
    let parsed = parsed_of(&untitled);
    assert_eq!(messages(&parsed)[0].name.as_deref(), Some("message.msg"));
}

#[cfg_attr(
    miri,
    ignore = "parses twenty nested messages, which Miri runs for minutes"
)]
#[test]
fn embedded_messages_past_sixteen_levels_are_left_out() {
    let mut fixture = order(false);
    for level in (1..20).rev() {
        fixture = Fixture {
            props: vec![(0x0037, text(&format!("Level {level}")))],
            messages: vec![fixture],
            ..Fixture::default()
        };
    }
    let mut raw = fixture.build();
    let mut subjects = Vec::new();
    loop {
        let parsed = crate::mail::receive::parse(&raw);
        subjects.push(parsed.subject.clone());
        let Some(next) = messages(&parsed)
            .first()
            .map(|message| message.data.clone())
        else {
            break;
        };
        raw = next;
    }
    let expected: Vec<String> = (1..=16).map(|level| format!("Level {level}")).collect();
    assert_eq!(subjects, expected);
}

/// A `multipart/signed` entity as Outlook keeps it in a signed message's attachment: a text and
/// an HTML body, an invoice, and the signature.
const SIGNED_ENTITY: &str = concat!(
    "Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\";\r\n",
    " micalg=sha-256; boundary=\"outer\"\r\n",
    "\r\n",
    "--outer\r\n",
    "Content-Type: multipart/mixed; boundary=\"mixed\"\r\n",
    "\r\n",
    "--mixed\r\n",
    "Content-Type: multipart/alternative; boundary=\"alt\"\r\n",
    "\r\n",
    "--alt\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Signed hello.\r\n",
    "--alt\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "\r\n",
    "<p>Signed hello.</p>\r\n",
    "--alt--\r\n",
    "--mixed\r\n",
    "Content-Type: application/pdf; name=\"invoice.pdf\"\r\n",
    "Content-Disposition: attachment; filename=\"invoice.pdf\"\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "JVBERi0xLjcK\r\n",
    "--mixed--\r\n",
    "--outer\r\n",
    "Content-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\n",
    "Content-Disposition: attachment; filename=\"smime.p7s\"\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "MIIB\r\n",
    "--outer--\r\n",
);

#[test]
fn a_multipart_signed_msg_gives_the_body_and_files_of_its_signed_content() {
    let signed = |class: &str| Fixture {
        props: vec![
            (0x001A, text(class)),
            (0x0037, text("Order 42")),
            (0x5D02, text("orders@example.com")),
            (0x1000, text("This message is signed.")),
        ],
        attachments: vec![vec![
            (0x3705, Written::Long(1)),
            (0x3701, Written::Binary(SIGNED_ENTITY.as_bytes().to_vec())),
            (0x3707, text("smime.p7m")),
            (0x370E, text("multipart/signed")),
        ]],
        ..Fixture::default()
    };
    let parsed = parsed_of(&signed("IPM.Note.SMIME.MultipartSigned"));
    assert_eq!(parsed.subject, "Order 42");
    assert_eq!(
        parsed.from.as_ref().map(|from| from.address.as_str()),
        Some("orders@example.com")
    );
    assert_eq!(parsed.text.as_deref().map(str::trim), Some("Signed hello."));
    assert_eq!(
        parsed.html.as_deref().map(str::trim),
        Some("<p>Signed hello.</p>")
    );
    let names: Vec<_> = parsed
        .attachments
        .iter()
        .map(|a| a.name.as_deref())
        .collect();
    assert_eq!(names, [Some("invoice.pdf"), Some("smime.p7s")]);
    assert_eq!(parsed.attachments[0].data, b"%PDF-1.7\n");
    let plain = parsed_of(&signed("IPM.Note"));
    assert_eq!(plain.text.as_deref(), Some("This message is signed."));
    let names: Vec<_> = plain
        .attachments
        .iter()
        .map(|a| a.name.as_deref())
        .collect();
    assert_eq!(names, [Some("smime.p7m")]);
}

/// A DER ContentInfo of `signedData` whose eContent is `content`.
fn opaque_blob(content: &[u8]) -> Vec<u8> {
    fn tlv(tag: u8, contents: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        match u8::try_from(contents.len()) {
            Ok(short) if short < 0x80 => out.push(short),
            _ => {
                out.push(0x82);
                out.extend(u16::try_from(contents.len()).unwrap().to_be_bytes());
            }
        }
        out.extend(contents);
        out
    }
    let oid = |last: u8| {
        tlv(
            0x06,
            &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, last],
        )
    };
    let mut encapsulated = oid(1);
    encapsulated.extend(tlv(0xA0, &tlv(0x04, content)));
    let mut signed = tlv(0x02, &[1]);
    signed.extend(tlv(0x31, &[]));
    signed.extend(tlv(0x30, &encapsulated));
    signed.extend(tlv(0x31, &[]));
    let mut info = oid(2);
    info.extend(tlv(0xA0, &tlv(0x30, &signed)));
    tlv(0x30, &info)
}

#[test]
fn an_opaque_signed_msg_gives_its_signed_content() {
    let opaque = |blob: Vec<u8>| Fixture {
        props: vec![
            (0x001A, text("IPM.Note.SMIME")),
            (0x0037, text("Order 42")),
            (0x5D02, text("orders@example.com")),
        ],
        attachments: vec![vec![
            (0x3705, Written::Long(1)),
            (0x3701, Written::Binary(blob)),
            (0x3707, text("smime.p7m")),
            (0x370E, text("application/pkcs7-mime")),
        ]],
        ..Fixture::default()
    };
    let parsed = parsed_of(&opaque(opaque_blob(SIGNED_ENTITY.as_bytes())));
    assert_eq!(parsed.subject, "Order 42");
    assert_eq!(parsed.text.as_deref().map(str::trim), Some("Signed hello."));
    let names: Vec<_> = parsed
        .attachments
        .iter()
        .map(|a| a.name.as_deref())
        .collect();
    assert_eq!(names, [Some("invoice.pdf"), Some("smime.p7s")]);
    // An encrypted `.msg` has no content to take out, and keeps its attachment.
    let encrypted = parsed_of(&opaque(b"\x30\x03\x02\x01\x00".to_vec()));
    assert_eq!(encrypted.text, None);
    assert_eq!(encrypted.attachments.len(), 1);
}

#[test]
fn a_forwarded_eml_attachment_parses_again() {
    let inner = concat!(
        "From: Shop <orders@example.com>\r\n",
        "To: ada@example.com\r\n",
        "Subject: Order 42\r\n",
        "Content-Type: multipart/mixed; boundary=\"inner\"\r\n",
        "\r\n",
        "--inner\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Your order ships today.\r\n",
        "--inner\r\n",
        "Content-Type: application/pdf; name=\"invoice.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"invoice.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjcK\r\n",
        "--inner--\r\n",
    );
    let outer = format!(
        concat!(
            "From: ada@example.com\r\n",
            "To: bob@example.com\r\n",
            "Subject: Fwd: Order 42\r\n",
            "Content-Type: multipart/mixed; boundary=\"outer\"\r\n",
            "\r\n",
            "--outer\r\n",
            "Content-Type: text/plain\r\n",
            "\r\n",
            "See below.\r\n",
            "--outer\r\n",
            "Content-Type: message/rfc822\r\n",
            "Content-Disposition: attachment; filename=\"order.eml\"\r\n",
            "\r\n",
            "{}",
            "--outer--\r\n",
        ),
        inner
    );
    let parsed = crate::mail::receive::parse(outer.as_bytes());
    let forwarded = parsed
        .attachments
        .iter()
        .find(|attachment| attachment.media_type == "message/rfc822")
        .unwrap();
    assert_eq!(forwarded.name.as_deref(), Some("order.eml"));
    let again = crate::mail::receive::parse(&forwarded.data);
    assert_eq!(again.subject, "Order 42");
    assert_eq!(
        again.text.as_deref().map(str::trim),
        Some("Your order ships today.")
    );
    let names: Vec<_> = again
        .attachments
        .iter()
        .map(|a| a.name.as_deref())
        .collect();
    assert_eq!(names, [Some("invoice.pdf")]);
}

/// Each of these takes several times its size when nothing asks the memory limit: a record per open
/// RTF group, text whose letters grow as they are decoded, a copy of an embedded message, and an
/// entry per property.
#[cfg_attr(miri, ignore = "it reads many megabytes")]
#[test]
fn an_outlook_file_stops_at_the_memory_limit_while_it_is_read() {
    const LIMIT: usize = 4 << 20;
    let with = |props: Written16| Fixture {
        props,
        ..Fixture::default()
    };
    let html = |bytes: Vec<u8>| with(vec![(0x1013, Written::Binary(bytes))]);
    let groups = with(vec![(
        0x1009,
        Written::Binary(stored("{".repeat(900_000).as_bytes())),
    )]);
    let letters = html(vec![0x80; 1_500_000]);
    let embedded = Fixture {
        messages: vec![html(vec![b'a'; 1_400_000])],
        ..Fixture::default()
    };
    let properties = Fixture {
        recipients: vec![
            (0x4000..0x4000 + 9_000)
                .map(|id| (id, Written::Long(1)))
                .collect();
            20
        ],
        ..Fixture::default()
    };
    let mut wrong = Vec::new();
    for (what, fixture) in [
        ("groups", groups),
        ("letters", letters),
        ("embedded", embedded),
        ("properties", properties),
    ] {
        let raw = fixture.build();
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        ctx.set_memory_limit(LIMIT);
        drop(crate::mail::receive::parse(&raw));
        let peak = ctx.memory_peak();
        if peak > LIMIT + LIMIT / 8 || ctx.memory_breach().is_none() {
            wrong.push(format!("{what}: {peak} bytes for a file of {}", raw.len()));
        }
    }
    assert!(wrong.is_empty(), "past a limit of {LIMIT}: {wrong:#?}");
}

/// The transport headers are copied once with an empty line behind them, and the copy asks the
/// memory limit for its whole block.
#[test]
#[cfg_attr(miri, ignore = "it parses 3 MB many times")]
fn the_headers_of_an_outlook_file_stop_at_the_memory_limit() {
    let raw = Fixture {
        props: vec![(0x007D, text(&format!("X: {}", "a".repeat(3 << 20))))],
        ..Fixture::default()
    }
    .build();
    let past = crate::tests::limit::most_past_the_limit_in(|_ctx| {
        drop(crate::mail::receive::parse(&raw));
    });
    assert!(past < 256 << 10, "{past} bytes past the limit");
}

/// A file of nothing but the sectors that list the sectors of the allocation table. Each of them has
/// 127 free entries and the number of the next one. It has no directory, so it is no message.
fn sectors_of_a_list(count: u32) -> Vec<u8> {
    const FREE: u32 = 0xFFFF_FFFF;
    const END: u32 = 0xFFFF_FFFE;
    let mut raw = Fixture::default().build();
    raw.truncate(512);
    // Version 3 with sectors of 512 bytes, and no sector in the header's own part of the list.
    raw[26..28].copy_from_slice(&3u16.to_le_bytes());
    raw[30..32].copy_from_slice(&9u16.to_le_bytes());
    raw[40..44].copy_from_slice(&0u32.to_le_bytes());
    raw[68..72].copy_from_slice(&0u32.to_le_bytes());
    raw[72..76].copy_from_slice(&count.to_le_bytes());
    raw[76..].fill(0xFF);
    for sector in 1..=count {
        for _ in 0..127 {
            raw.extend_from_slice(&FREE.to_le_bytes());
        }
        let next = if sector == count { END } else { sector };
        raw.extend_from_slice(&next.to_le_bytes());
    }
    raw
}

/// The most bytes one parse of `raw` has past its memory limit.
fn past_the_limit(raw: &[u8]) -> usize {
    crate::tests::limit::most_past_the_limit_in(|_ctx| {
        drop(crate::mail::receive::parse(raw));
    })
}

/// A message with `count` recipients that have no properties.
fn with_recipients(count: usize) -> Fixture {
    Fixture {
        recipients: vec![Written16::new(); count],
        ..Fixture::default()
    }
}

/// The reader keeps each entry of the file's directory in memory, where an entry takes several
/// times its 128 bytes.
#[test]
#[cfg_attr(miri, ignore = "it parses megabytes many times")]
fn the_directory_of_an_outlook_file_stops_at_the_memory_limit() {
    let past = past_the_limit(&with_recipients(8_000).build());
    assert!(past < 256 << 10, "{past} bytes past the limit");
}

/// The copy of an embedded message has a directory of its own.
#[test]
#[cfg_attr(miri, ignore = "it parses megabytes many times")]
fn the_copy_of_an_embedded_message_stops_at_the_memory_limit() {
    let raw = Fixture {
        messages: vec![with_recipients(5_000)],
        ..Fixture::default()
    }
    .build();
    let past = past_the_limit(&raw);
    assert!(past < 256 << 10, "{past} bytes past the limit");
}

#[test]
#[cfg_attr(miri, ignore = "it parses megabytes many times")]
fn the_sector_tables_of_an_outlook_file_stop_at_the_memory_limit() {
    let past = past_the_limit(&sectors_of_a_list(8_000));
    assert!(past < 256 << 10, "{past} bytes past the limit");
}

/// The limit changes nothing in a file that fits it.
#[test]
#[cfg_attr(miri, ignore = "it takes minutes with two recipients")]
fn an_outlook_file_with_many_recipients_is_read_within_the_limit() {
    const COUNT: usize = 300;
    let raw = Fixture {
        messages: vec![with_recipients(COUNT)],
        ..with_recipients(COUNT)
    }
    .build();
    let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
    ctx.set_memory_limit(16 << 20);
    let parsed = crate::mail::receive::parse(&raw);
    assert!(ctx.memory_breach().is_none());
    let copies = messages(&parsed);
    assert_eq!(copies.len(), 1);
    let copy = message_of(&copies[0].data).unwrap();
    assert_eq!(copy.recipients.len(), COUNT);
}

#[test]
fn rtf_without_fromhtml_gives_no_html() {
    let rtf = decompress(SIMPLE).unwrap();
    assert_eq!(html_of(&rtf), None);
    assert_eq!(html_of(br"{\rtf1\ansi\fromhtml0 {\*\htmltag <p>}}"), None);
}
