//! An opaque S/MIME signed part, opened: the MIME entity it signs (RFC 8551, RFC 5652,
//! `rule:core-classes/mail-receive`).
//!
//! A signed message sent as `application/pkcs7-mime` carries its content inside a CMS
//! ContentInfo, so a reader that does not open it sees one binary part and no body. [`content`]
//! takes the signed content out, and `receive::bodied` parses it as MIME and puts its text, HTML
//! and attachments where the part was. An encrypted part (`envelopedData`) gives `None` and stays
//! an attachment, because no key is available. The signature is not checked.
//!
//! **The decoder is a bounded BER reader of its own.** Real signed mail is BER, with indefinite
//! lengths and the content cut into constructed OCTET STRING chunks, and the `der` crate refuses
//! both. [`content`] follows one path alone: ContentInfo → SignedData → EncapsulatedContentInfo
//! → eContent. Every length is checked against the bytes left, an indefinite length is walked
//! to its end-of-contents, and both nest at most [`MAX_NESTING`] levels, so a crafted blob stops.
//!
//! **What it spends** (`rule:programs/memory-priority`): one copy of the signed content, smaller
//! than the part, charged to the request with the message. The copy asks the memory limit first.

/// The DER bytes of the OID `signedData`, 1.2.840.113549.1.7.2.
const SIGNED_DATA: [u8; 9] = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];

/// The most BER elements one element is nested in while it is read. A real ContentInfo nests
/// about ten deep, so a blob past this is not one.
const MAX_NESTING: usize = 64;

/// The identifier octets this reader compares: a SEQUENCE, a SET, an INTEGER, an OID, an OCTET
/// STRING in its two forms, and the context tag `[0]` constructed.
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const INTEGER: u8 = 0x02;
const OID: u8 = 0x06;
const OCTETS: u8 = 0x04;
const OCTETS_CONSTRUCTED: u8 = 0x24;
const EXPLICIT_0: u8 = 0xA0;

/// Whether the received part `part` is an opaque S/MIME part by its type:
/// `application/pkcs7-mime` or `application/x-pkcs7-mime`, with any `smime-type` or none.
pub(crate) fn is_pkcs7(part: &super::Received) -> bool {
    matches!(
        part.media_type.as_str(),
        "application/pkcs7-mime" | "application/x-pkcs7-mime"
    )
}

/// The signed content of the CMS ContentInfo `ber`: the bytes of its eContent, the chunks of a
/// constructed one joined. `None` when `ber` is not `signedData` with an eContent, such as an
/// encrypted message, a detached signature or bytes that are not BER. `None` also where the request
/// cannot hold the copy.
pub(crate) fn content(ber: &[u8]) -> Option<Vec<u8>> {
    let (info, _) = element(ber, 0)?;
    let mut info = info.expect(SEQUENCE)?;
    let kind = next(&mut info)?.expect(OID)?;
    if kind != SIGNED_DATA {
        return None;
    }
    let mut explicit = next(&mut info)?.expect(EXPLICIT_0)?;
    let mut signed = next(&mut explicit)?.expect(SEQUENCE)?;
    next(&mut signed)?.expect(INTEGER)?;
    next(&mut signed)?.expect(SET)?;
    let mut encapsulated = next(&mut signed)?.expect(SEQUENCE)?;
    next(&mut encapsulated)?.expect(OID)?;
    let mut wrapped = next(&mut encapsulated)?.expect(EXPLICIT_0)?;
    let octets = next(&mut wrapped)?;
    // The joined chunks are never longer than the element they are in, so `out` does not grow.
    let most = octets.contents.len();
    if !nvs_runtime::budget::affords(most) {
        return None;
    }
    let mut out = Vec::with_capacity(most);
    joined(&octets, &mut out, 0)?;
    Some(out)
}

/// One BER element: its first identifier octet and its contents, without an end-of-contents.
#[derive(Debug, Clone, Copy)]
struct Element<'a> {
    tag: u8,
    contents: &'a [u8],
}

impl<'a> Element<'a> {
    /// The contents when the identifier is `tag`.
    fn expect(self, tag: u8) -> Option<&'a [u8]> {
        (self.tag == tag).then_some(self.contents)
    }
}

/// The next element of `contents`, which moves past it. `None` at the end, at an
/// end-of-contents, or for an element that is not BER.
fn next<'a>(contents: &mut &'a [u8]) -> Option<Element<'a>> {
    let (found, rest) = element(contents, 0)?;
    *contents = rest;
    Some(found)
}

/// The element at the start of `input`, nested `depth` levels, and the bytes after it. An
/// end-of-contents (`00 00`) is not an element, so it gives `None`.
fn element(input: &[u8], depth: usize) -> Option<(Element<'_>, &[u8])> {
    if depth > MAX_NESTING {
        return None;
    }
    let (&tag, mut rest) = input.split_first()?;
    if tag == 0 {
        return None;
    }
    if tag & 0x1F == 0x1F {
        // A tag number past 30 takes more octets, each but the last with its high bit set.
        let more = rest.iter().position(|byte| byte & 0x80 == 0)?;
        rest = &rest[more + 1..];
    }
    let (&first, rest) = rest.split_first()?;
    if first == 0x80 {
        // An indefinite length: only a constructed element has one, and its children run to an
        // end-of-contents.
        if tag & 0x20 == 0 {
            return None;
        }
        let mut after = rest;
        while !after.starts_with(&[0, 0]) {
            (_, after) = element(after, depth + 1)?;
        }
        let used = rest.len() - after.len();
        return Some((
            Element {
                tag,
                contents: &rest[..used],
            },
            &after[2..],
        ));
    }
    let (length, rest) = if first & 0x80 == 0 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7F);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let length = rest[..count]
            .iter()
            .fold(0usize, |sum, &byte| (sum << 8) | usize::from(byte));
        (length, &rest[count..])
    };
    if length > rest.len() {
        return None;
    }
    Some((
        Element {
            tag,
            contents: &rest[..length],
        },
        &rest[length..],
    ))
}

/// The bytes of the OCTET STRING `octets` appended to `out`: its contents when it is
/// primitive, and each chunk in order when it is constructed. `None` for any other element.
fn joined(octets: &Element<'_>, out: &mut Vec<u8>, depth: usize) -> Option<()> {
    match octets.tag {
        OCTETS => {
            out.extend_from_slice(octets.contents);
            Some(())
        }
        OCTETS_CONSTRUCTED if depth < MAX_NESTING => {
            let mut chunks = octets.contents;
            while !chunks.is_empty() {
                let (chunk, rest) = element(chunks, depth + 1)?;
                joined(&chunk, out, depth + 1)?;
                chunks = rest;
            }
            Some(())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
