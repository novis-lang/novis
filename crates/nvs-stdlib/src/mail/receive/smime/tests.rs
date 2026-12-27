//! An opaque S/MIME part: its content in DER and in BER, an encrypted one, and the depth bound.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::mail::receive::{MAX_DEPTH, parse};

/// The DER bytes of the OIDs `data` and `envelopedData`.
const DATA: [u8; 9] = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01];
const ENVELOPED_DATA: [u8; 9] = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x03];

/// One element with a definite length.
fn tlv(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match contents.len() {
        short @ 0..=0x7F => out.push(u8::try_from(short).unwrap()),
        long => {
            let bytes = u32::try_from(long).unwrap().to_be_bytes();
            let skip = bytes.iter().take_while(|&&byte| byte == 0).count();
            out.push(0x80 | u8::try_from(4 - skip).unwrap());
            out.extend(&bytes[skip..]);
        }
    }
    out.extend(contents);
    out
}

/// One constructed element with an indefinite length.
fn indefinite(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, 0x80];
    out.extend(contents);
    out.extend([0, 0]);
    out
}

/// A ContentInfo of `signedData` that carries `content`: in DER, or in BER with indefinite
/// lengths and the content cut into chunks of seven bytes.
fn signed(content: &[u8], ber: bool) -> Vec<u8> {
    let wrap = |tag: u8, contents: &[u8]| {
        if ber {
            indefinite(tag, contents)
        } else {
            tlv(tag, contents)
        }
    };
    let octets = if ber {
        let chunks: Vec<u8> = content
            .chunks(7)
            .flat_map(|chunk| tlv(OCTETS, chunk))
            .collect();
        indefinite(OCTETS_CONSTRUCTED, &chunks)
    } else {
        tlv(OCTETS, content)
    };
    let mut encapsulated = tlv(OID, &DATA);
    encapsulated.extend(wrap(EXPLICIT_0, &octets));
    let sha256 = tlv(
        SEQUENCE,
        &tlv(OID, &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01]),
    );
    let mut signed_data = tlv(INTEGER, &[1]);
    signed_data.extend(tlv(SET, &sha256));
    signed_data.extend(wrap(SEQUENCE, &encapsulated));
    signed_data.extend(tlv(SET, &[]));
    let mut info = tlv(OID, &SIGNED_DATA);
    info.extend(wrap(EXPLICIT_0, &wrap(SEQUENCE, &signed_data)));
    wrap(SEQUENCE, &info)
}

/// Each signed layer inside a signed layer is opened while the outer ones are still in memory. The
/// request's memory limit is asked before each copy, so the layers stop at it.
#[test]
#[cfg_attr(miri, ignore = "it copies megabytes")]
fn nested_signed_layers_stop_at_the_memory_limit() {
    const LIMIT: usize = 8 << 20;
    let layer = |blob: &[u8]| {
        let mut raw = b"Content-Type: application/pkcs7-mime; name=smime.p7m\r\n\
            Content-Transfer-Encoding: binary\r\n\r\n"
            .to_vec();
        raw.extend_from_slice(blob);
        raw
    };
    let mut raw = b"Content-Type: application/octet-stream\r\n\r\n".to_vec();
    raw.resize(1 << 20, b'x');
    for _ in 0..MAX_DEPTH - 1 {
        raw = layer(&signed(&raw, false));
    }
    let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
    ctx.set_memory_limit(LIMIT);
    drop(parse(&raw));
    let peak = ctx.memory_peak();
    assert!(
        peak <= LIMIT + LIMIT / 4,
        "the request held {peak} bytes under a limit of {LIMIT}"
    );
    assert!(ctx.memory_breach().is_some(), "nothing was refused");
}

/// The MIME entity a signed message from Shop signs: a text body and one file.
const ENTITY: &str = concat!(
    "Content-Type: multipart/mixed; boundary=\"in\"\r\n",
    "\r\n",
    "--in\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "\r\n",
    "Your order ships today.\r\n",
    "--in\r\n",
    "Content-Type: text/csv; name=\"list.csv\"\r\n",
    "Content-Disposition: attachment; filename=\"list.csv\"\r\n",
    "\r\n",
    "item,count\r\n",
    "--in--\r\n",
);

/// A pkcs7 part, headers and body, whose bytes are `blob`.
fn pkcs7_part(blob: &[u8]) -> String {
    format!(
        concat!(
            "Content-Type: application/pkcs7-mime; smime-type=signed-data; name=\"smime.p7m\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "{}\r\n",
        ),
        STANDARD.encode(blob)
    )
}

/// A message from Shop whose whole body is the pkcs7 part `blob`.
fn eml(blob: &[u8]) -> Vec<u8> {
    let mut out = String::from(concat!(
        "From: Shop <orders@example.com>\r\n",
        "To: ada@example.com\r\n",
        "Subject: Order 42\r\n",
        "MIME-Version: 1.0\r\n",
    ));
    out.push_str(&pkcs7_part(blob));
    out.into_bytes()
}

/// Asserts that `raw` parsed gives the text and the file of [`ENTITY`], and the outer headers.
fn assert_opened(raw: &[u8]) {
    let parsed = parse(raw);
    assert_eq!(parsed.subject, "Order 42");
    assert_eq!(
        parsed.from.as_ref().map(|from| from.address.as_str()),
        Some("orders@example.com")
    );
    assert_eq!(
        parsed.text.as_deref().map(str::trim),
        Some("Your order ships today.")
    );
    assert_eq!(parsed.attachments.len(), 1);
    assert_eq!(parsed.attachments[0].name.as_deref(), Some("list.csv"));
    assert_eq!(parsed.attachments[0].media_type, "text/csv");
    // The line break before a boundary belongs to the boundary.
    assert_eq!(parsed.attachments[0].data, b"item,count");
}

// covers: Core\Mail\Message::parse, Core\Mail\Message::text, Core\Mail\Message::attachments
#[test]
fn an_opaque_signed_message_gives_its_content() {
    let blob = signed(ENTITY.as_bytes(), false);
    assert_eq!(content(&blob).as_deref(), Some(ENTITY.as_bytes()));
    assert_opened(&eml(&blob));
}

// covers: Core\Mail\Message::parse, Core\Mail\Message::text, Core\Mail\Message::attachments
#[test]
fn an_indefinite_length_ber_signed_message_gives_its_content() {
    let blob = signed(ENTITY.as_bytes(), true);
    assert_eq!(content(&blob).as_deref(), Some(ENTITY.as_bytes()));
    assert_opened(&eml(&blob));
    // A blob cut short, or one whose end-of-contents is missing, gives nothing.
    assert_eq!(content(&blob[..blob.len() - 2]), None);
    assert_eq!(content(&blob[..blob.len() / 2]), None);
}

// covers: Core\Mail\Message::attachments
#[test]
fn an_encrypted_message_stays_an_attachment() {
    let mut info = tlv(OID, &ENVELOPED_DATA);
    info.extend(tlv(EXPLICIT_0, &tlv(SEQUENCE, &tlv(INTEGER, &[0]))));
    let blob = tlv(SEQUENCE, &info);
    assert_eq!(content(&blob), None);
    let parsed = parse(&eml(&blob));
    assert_eq!(parsed.text, None);
    assert_eq!(parsed.attachments.len(), 1);
    assert_eq!(parsed.attachments[0].media_type, "application/pkcs7-mime");
    assert_eq!(parsed.attachments[0].data, blob);
}

// covers: Core\Mail\Message::parse, Core\Mail\Message::attachments
#[cfg_attr(
    miri,
    ignore = "parses two messages of nested signed layers, which Miri runs for minutes"
)]
#[test]
fn a_signed_message_inside_a_signed_message_counts_toward_the_depth() {
    // `layers` signed layers around a text body. The message is depth 1, and each layer opened
    // is one level deeper.
    let nested = |layers: usize| {
        let mut entity = b"Content-Type: text/plain\r\n\r\nDeep.\r\n".to_vec();
        for _ in 1..layers {
            entity = pkcs7_part(&signed(&entity, true)).into_bytes();
        }
        eml(&signed(&entity, true))
    };
    let opened = parse(&nested(MAX_DEPTH - 1));
    assert_eq!(opened.text.as_deref().map(str::trim), Some("Deep."));
    assert!(opened.attachments.is_empty());

    let stopped = parse(&nested(MAX_DEPTH));
    assert_eq!(stopped.text, None);
    assert_eq!(stopped.attachments.len(), 1);
    assert_eq!(stopped.attachments[0].media_type, "application/pkcs7-mime");
}

#[test]
fn ber_lengths_and_tags_past_the_input_give_nothing() {
    assert_eq!(content(&[]), None);
    assert_eq!(content(&[SEQUENCE, 0x84, 0xFF, 0xFF, 0xFF, 0xFF]), None);
    assert_eq!(content(&[SEQUENCE, 0x85, 0, 0, 0, 0, 1]), None);
    assert_eq!(content(&[OCTETS, 0x80, 0, 0]), None);
    assert_eq!(content(&[0x1F, 0xFF, 0xFF]), None);
    // Nesting past the bound stops, and does not overflow the stack.
    let mut deep = Vec::new();
    for _ in 0..10_000 {
        deep.extend([SEQUENCE, 0x80]);
    }
    assert_eq!(content(&deep), None);
}

/// A member may be called with only `STACK_RESERVE`, 256 KiB, left on its task's stack. The
/// deepest chunks that are read take half of that at most on a debug build, and one level
/// more gives nothing.
#[test]
#[cfg_attr(miri, ignore = "Miri has frames of its own size")]
fn the_deepest_chunks_are_joined_on_a_small_stack() {
    for (levels, read) in [
        (MAX_NESTING - 1, true),
        (MAX_NESTING, false),
        (2_000, false),
    ] {
        let chunks = (0..levels).fold(tlv(OCTETS, b"bottom"), |inner, _| {
            indefinite(OCTETS_CONSTRUCTED, &inner)
        });
        let content = std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(move || {
                let octets = Element {
                    tag: OCTETS_CONSTRUCTED,
                    contents: &chunks,
                };
                let mut out = Vec::new();
                joined(&octets, &mut out, 0).map(|()| out)
            })
            .expect("a thread")
            .join()
            .expect("no stack overflow");
        assert_eq!(content, read.then(|| b"bottom".to_vec()), "{levels}");
    }
}
