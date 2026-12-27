//! A `winmail.dat` part, read: the files and the body inside it ([MS-OXTNEF],
//! `rule:core-classes/mail-outlook`).
//!
//! Outlook sends a message as TNEF when it keeps formatting a MIME message cannot carry. The
//! reader gets one `application/ms-tnef` part, often named `winmail.dat`, and the files the
//! sender attached are inside it. [`read`] turns that part into the files and the body it
//! carries, and `receive::bodied` puts the files where the part was.
//!
//! **The stream.** After the 4-byte signature and a 2-byte key, each attribute is a level byte,
//! a 4-byte id, a 4-byte length, the data and a 2-byte checksum: the sum of the data's bytes.
//! `attAttachRendData` starts each attachment, and the attributes after it describe that one.
//! The MAPI properties in `attMSGProps` and `attAttachment` are decoded by the same
//! [`outlook::value`] as a `.msg`'s, through TNEF's own framing ([`props`]).
//!
//! **What is kept, and what is skipped.** An attribute with a bad checksum is skipped, and the
//! rest are read. A length past the input stops the read, and [`read`] gives `None`, so the
//! caller keeps the part as it was: a half-read `winmail.dat` must not hide the original. A
//! message inside TNEF (an attachment of method 5) is left out, as an OLE or by-reference one is.
//!
//! **What it spends** (`rule:programs/memory-priority`): one copy of each file and of the body,
//! about the size of the part, charged to the request with the message. Each copy asks the memory
//! limit first.

use encoding_rs::Encoding;

use super::outlook::{self, Prop, Props};

/// The first four bytes of every TNEF stream.
pub(crate) const SIGNATURE: [u8; 4] = [0x78, 0x9F, 0x3E, 0x22];

/// `attBody`: the plain text body, in the OEM code page.
const ATT_BODY: u16 = 0x800C;
/// `attAttachData`: the bytes of the current attachment.
const ATT_ATTACH_DATA: u16 = 0x800F;
/// `attAttachTitle`: the short name of the current attachment, in the OEM code page.
const ATT_ATTACH_TITLE: u16 = 0x8010;
/// `attAttachRendData`: starts an attachment.
const ATT_ATTACH_REND_DATA: u16 = 0x9002;
/// `attMSGProps`: the message's MAPI properties.
const ATT_MSG_PROPS: u16 = 0x9003;
/// `attAttachment`: the current attachment's MAPI properties.
const ATT_ATTACHMENT: u16 = 0x9005;
/// `attOemCodepage`: the code page of the attributes that are not MAPI properties.
const ATT_OEM_CODEPAGE: u16 = 0x9007;

/// `PidTagAttachDataBinary`, `PidTagAttachMethod` and `PidTagAttachLongFilename`.
const ATTACH_DATA: u16 = 0x3701;
const ATTACH_METHOD: u16 = 0x3705;
const ATTACH_LONG_NAME: u16 = 0x3707;

/// The multi-value bit of a property type.
const MULTI_VALUED: u16 = 0x1000;

/// What a TNEF part carries: its files, in order, and its two bodies.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Tnef {
    /// Each attachment by value, at most [`super::MAX_PARTS`].
    pub files: Vec<super::Received>,
    /// The plain text body: `PidTagBody`, else `attBody`.
    pub text: Option<String>,
    /// The HTML body: `PidTagHtml`, else the HTML inside the compressed RTF.
    pub html: Option<String>,
}

/// Whether the received part `part` is TNEF: its type is `application/ms-tnef` or its name is
/// `winmail.dat`, and its bytes start with [`SIGNATURE`].
pub(crate) fn is_tnef(part: &super::Received) -> bool {
    let typed = matches!(
        part.media_type.as_str(),
        "application/ms-tnef" | "application/vnd.ms-tnef"
    );
    let named = part
        .name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("winmail.dat"));
    (typed || named) && part.data.starts_with(&SIGNATURE)
}

/// One attachment while it is read: its MAPI properties, its data and its title.
#[derive(Default)]
struct Pending {
    props: Props,
    data: Option<Vec<u8>>,
    title: Option<Vec<u8>>,
}

/// The TNEF stream `raw` read into its files and bodies, or `None` when it is not TNEF or an
/// attribute's length runs past the input.
pub(crate) fn read(raw: &[u8]) -> Option<Tnef> {
    let mut at = Reader {
        bytes: raw.strip_prefix(&SIGNATURE)?,
    };
    at.take(2)?;
    let mut message = Props::default();
    let mut body: Option<Vec<u8>> = None;
    let mut oem: Option<i32> = None;
    let mut pending: Vec<Pending> = Vec::new();
    while !at.bytes.is_empty() {
        at.take(1)?;
        // The high half of an id is the attribute's type, which the low half already decides.
        let id = at.u16()?;
        at.take(2)?;
        let length = usize::try_from(at.u32()?).ok()?;
        let data = at.take(length)?;
        let checksum = at.u16()?;
        let sum = data
            .iter()
            .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
        if sum != checksum {
            continue;
        }
        match id {
            ATT_BODY => body = super::copy_of(data),
            ATT_MSG_PROPS => message = props(data),
            ATT_OEM_CODEPAGE => {
                oem = data
                    .get(..4)
                    .map(|page| i32::from_le_bytes([page[0], page[1], page[2], page[3]]));
            }
            ATT_ATTACH_REND_DATA if pending.len() < super::MAX_PARTS => {
                pending.push(Pending::default());
            }
            ATT_ATTACH_DATA | ATT_ATTACH_TITLE | ATT_ATTACHMENT => {
                let Some(current) = pending.last_mut() else {
                    continue;
                };
                match id {
                    ATT_ATTACH_DATA => current.data = super::copy_of(data),
                    ATT_ATTACH_TITLE => current.title = super::copy_of(data),
                    _ => current.props = props(data),
                }
            }
            _ => {}
        }
    }
    let oem = oem
        .and_then(outlook::code_page)
        .unwrap_or(encoding_rs::WINDOWS_1252);
    let (html, text) = outlook::bodies(&message, encoding_of(&message, oem));
    let text = text.or_else(|| {
        let body = body?;
        let end = body
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(0, |last| last + 1);
        Some(outlook::decode(&body[..end], oem)).filter(|text| !text.is_empty())
    });
    let files = pending
        .into_iter()
        .filter_map(|each| file(each, oem))
        .collect();
    Some(Tnef { files, text, html })
}

/// The encoding of the `PT_STRING8` values of `props`: their own code page, else the OEM code
/// page `oem`.
fn encoding_of(props: &Props, oem: &'static Encoding) -> &'static Encoding {
    [outlook::INTERNET_CODEPAGE, outlook::MESSAGE_CODEPAGE]
        .into_iter()
        .find_map(|id| props.long(id).and_then(outlook::code_page))
        .unwrap_or(oem)
}

/// One attachment as a received file, or `None` for a message inside TNEF, an OLE or
/// by-reference attachment, or one with no data. The long file name wins over the title, and
/// the title over the short file name.
fn file(pending: Pending, oem: &'static Encoding) -> Option<super::Received> {
    let Pending {
        mut props,
        data,
        title,
    } = pending;
    let encoding = encoding_of(&props, oem);
    if props.long(ATTACH_METHOD).is_none() {
        props.insert(ATTACH_METHOD, Prop::Long(1));
    }
    if props.binary(ATTACH_DATA).is_none() {
        props.insert(ATTACH_DATA, Prop::Binary(data?));
    }
    let long = props
        .text(ATTACH_LONG_NAME, encoding)
        .filter(|name| !name.trim().is_empty());
    if long.is_none()
        && let Some(title) = title
    {
        let end = title
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(title.len());
        props.insert(
            ATTACH_LONG_NAME,
            Prop::Text(outlook::decode(&title[..end], oem)),
        );
    }
    outlook::by_value(&props, encoding)
}

/// The MAPI properties of one `attMSGProps` or `attAttachment` value: a count, then each
/// property's type, id, name when it is a named property, and value. A value this reader does
/// not decode is passed over, and a property that runs past `data` ends the list with what
/// came before it.
fn props(data: &[u8]) -> Props {
    let mut out = Props::default();
    let mut at = Reader { bytes: data };
    let Some(count) = at.u32() else {
        return out;
    };
    for _ in (0..count).take(outlook::MAX_PROPERTIES) {
        let Some((id, prop)) = property(&mut at) else {
            break;
        };
        if let Some(prop) = prop {
            out.insert(id, prop);
        }
    }
    out
}

/// One property of a TNEF property list: its id and its value, `None` for a value this reader
/// does not keep. The outer `None` means the list ends here.
fn property(at: &mut Reader<'_>) -> Option<(u16, Option<Prop>)> {
    let kind = at.u16()?;
    let id = at.u16()?;
    if id >= 0x8000 {
        at.take(16)?;
        match at.u32()? {
            0 => {
                at.u32()?;
            }
            1 => {
                let length = usize::try_from(at.u32()?).ok()?;
                at.padded(length)?;
            }
            _ => return None,
        }
    }
    let base = kind & !MULTI_VALUED;
    let multi = kind & MULTI_VALUED != 0;
    let size = match base {
        0x0002..=0x0004 | 0x000A | 0x000B => Some(4),
        0x0005..=0x0007 | 0x0014 | 0x0040 => Some(8),
        0x0048 => Some(16),
        0x000D | 0x001E | 0x001F | 0x0102 => None,
        _ => return None,
    };
    // A variable-size value is always a count and a list, and so is a multi-valued fixed one.
    let count = if multi || size.is_none() {
        at.u32()?
    } else {
        1
    };
    // Each value takes at least four bytes, so a count past that is a lie.
    if usize::try_from(count).ok()? > at.bytes.len() / 4 + 1 {
        return None;
    }
    let mut first = None;
    for index in 0..count {
        let value = match size {
            Some(size) => at.take(size)?,
            None => {
                let length = usize::try_from(at.u32()?).ok()?;
                at.padded(length)?
            }
        };
        if index == 0 && !multi {
            first = outlook::value(base, value);
        }
    }
    Some((id, first))
}

/// A cursor over the bytes not read yet. Every read stops at their end.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The next `length` bytes, or `None` when fewer are left.
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        Some(head)
    }

    /// The next `length` bytes, then the padding that brings the read to a multiple of four.
    fn padded(&mut self, length: usize) -> Option<&'a [u8]> {
        let value = self.take(length)?;
        let pad = (4 - length % 4) % 4;
        self.take(pad.min(self.bytes.len()))?;
        Some(value)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

#[cfg(test)]
mod tests;
