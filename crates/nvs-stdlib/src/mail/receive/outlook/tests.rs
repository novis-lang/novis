//! The MAPI reader: property streams in both string forms, code pages, values in their own
//! streams, compressed RTF and the HTML inside it, and a stream that declares more than the input.
//!
//! [`Fixture`] writes a `.msg` from a list of properties, recipients and attachments, in the
//! Unicode or the ANSI form, so no file from a real mailbox enters the tree.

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

/// A `.msg` file to write: the message's properties, its recipients and its attachments.
#[derive(Default)]
pub(super) struct Fixture {
    /// Text is written as `PT_STRING8` in windows-1252.
    pub ansi: bool,
    pub props: Written16,
    pub recipients: Vec<Written16>,
    pub attachments: Vec<Written16>,
}

impl Fixture {
    /// The fixture as the bytes of a compound file.
    pub(super) fn build(&self) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        let mut header = vec![0u8; 8];
        for count in [self.recipients.len(), self.attachments.len()] {
            header.extend_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
        }
        for count in [self.recipients.len(), self.attachments.len()] {
            header.extend_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
        }
        header.extend_from_slice(&[0; 8]);
        write_props(&mut file, Path::new("/"), header, &self.props, self.ansi);
        let objects = [("__recip_version1.0_#", &self.recipients), ("__attach_version1.0_#", &self.attachments)];
        for (prefix, list) in objects {
            for (n, props) in list.iter().enumerate() {
                let storage = Path::new("/").join(format!("{prefix}{n:08X}"));
                file.create_storage(&storage).unwrap();
                write_props(&mut file, &storage, vec![0; 8], props, self.ansi);
            }
        }
        file.flush().unwrap();
        file.into_inner().into_inner()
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
    file.create_stream(name).unwrap().write_all(&stream).unwrap();
}

fn text(value: &str) -> Written {
    Written::Text(value.to_owned())
}

/// A message with a subject, a body, one recipient and one attachment, in either form.
fn sample(ansi: bool) -> Fixture {
    Fixture {
        ansi,
        props: vec![(0x0037, text("Grüße from Shop")), (0x1000, text("Your order ships today."))],
        recipients: vec![vec![(0x3001, text("Ada Lovelace")), (0x0C15, Written::Long(1))]],
        attachments: vec![vec![(0x3707, text("Bestätigung.pdf")), (0x3705, Written::Long(1))]],
    }
}

#[test]
fn a_unicode_and_an_ansi_property_stream_read_the_same_text() {
    let unicode = message_of(&sample(false).build()).unwrap();
    let ansi = message_of(&sample(true).build()).unwrap();
    for message in [&unicode, &ansi] {
        let encoding = message.encoding();
        assert_eq!(message.props.text(0x0037, encoding).as_deref(), Some("Grüße from Shop"));
        assert_eq!(message.props.text(0x1000, encoding).as_deref(), Some("Your order ships today."));
        assert_eq!(message.recipients.len(), 1);
        assert_eq!(message.recipients[0].text(0x3001, encoding).as_deref(), Some("Ada Lovelace"));
        assert_eq!(message.recipients[0].long(0x0C15), Some(1));
        assert_eq!(message.attachments.len(), 1);
        let attachment = &message.attachments[0].props;
        assert_eq!(attachment.text(0x3707, encoding).as_deref(), Some("Bestätigung.pdf"));
    }
    assert!(matches!(unicode.props.get(0x0037), Some(Prop::Text(_))));
    assert!(matches!(ansi.props.get(0x0037), Some(Prop::Ansi(_))));
}

#[test]
fn an_ansi_string_is_decoded_with_the_internet_code_page_then_the_message_code_page() {
    let subject_of = |pages: &[(u16, i32)]| {
        let mut props = vec![(0x0037, Written::Ansi(vec![0xC4]))];
        props.extend(pages.iter().map(|&(id, page)| (id, Written::Long(page))));
        let message = message_of(&Fixture { props, ..Fixture::default() }.build()).unwrap();
        message.props.text(0x0037, message.encoding()).unwrap()
    };
    assert_eq!(subject_of(&[(INTERNET_CODEPAGE, 1251), (MESSAGE_CODEPAGE, 1253)]), "Д");
    assert_eq!(subject_of(&[(MESSAGE_CODEPAGE, 1253)]), "Δ");
    assert_eq!(subject_of(&[(INTERNET_CODEPAGE, 99_999), (MESSAGE_CODEPAGE, 1253)]), "Δ");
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
    assert_eq!(message.props.binary(0x0FFF), Some(&[1, 2, 3, 4, 5, 6, 7, 8, 9][..]));
    assert_eq!(message.props.long(0x0E07), Some(-7));
    assert_eq!(message.props.boolean(0x0E1B), Some(true));
    assert_eq!(message.props.time(0x0039), Some(unix));
    assert_eq!(message.props.len(), 5);
}

#[test]
fn a_declared_stream_size_past_the_input_reads_no_further_than_the_input() {
    let subject = "Shop ".repeat(1_000);
    let fixture = Fixture {
        props: vec![(0x0037, Written::Text(subject.clone())), (0x0E07, Written::Long(42))],
        ..Fixture::default()
    };
    let mut raw = fixture.build();
    assert_eq!(message_of(&raw).unwrap().props.text(0x0037, encoding_rs::UTF_8), Some(subject));
    let name: Vec<u8> = "__substg1.0_0037001F".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let entry = raw.windows(name.len()).position(|window| window == name).unwrap();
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
    assert_eq!(decompress(CROSSING).as_deref(), Some(&b"{\\rtf1 WXYZWXYZWXYZWXYZWXYZ}"[..]));
    assert_eq!(decompress(&stored(b"{\\rtf1 plain}")).as_deref(), Some(&b"{\\rtf1 plain}"[..]));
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

#[test]
fn rtf_without_fromhtml_gives_no_html() {
    let rtf = decompress(SIMPLE).unwrap();
    assert_eq!(html_of(&rtf), None);
    assert_eq!(html_of(br"{\rtf1\ansi\fromhtml0 {\*\htmltag <p>}}"), None);
}
