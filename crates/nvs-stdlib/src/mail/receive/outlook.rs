//! The MAPI reader under `Core\Mail\Message::parse`: an Outlook `.msg` or `.oft` file's compound
//! file, its property streams and the values in them (`rule:core-classes/mail-outlook`).
//!
//! **A `.msg` file is a compound file ([MS-CFB]) of property streams ([MS-OXMSG]).** The root
//! storage has the message's own properties in `__properties_version1.0`, after a 32-byte
//! header, and one storage per recipient and per attachment, each with its own stream after an
//! 8-byte header. An embedded message's storage has a 24-byte header. Each entry in a stream is
//! 16 bytes: the property tag, flags, and the value itself when it fits in 8 bytes, or its size
//! when it does not. A value that does not fit is the stream `__substg1.0_<id><type>` beside it.
//! [`message_at`] reads one message storage into a [`Message`] of [`Props`].
//!
//! **The value decoding is one function, [`value`],** which TNEF calls too, because a
//! `winmail.dat` carries the same property types in its own framing.
//!
//! **Text in either form reads the same.** `PT_UNICODE` is UTF-16LE. `PT_STRING8` is kept as its
//! bytes and decoded by [`Props::text`] with the message's code page: [`Message::encoding`] is
//! `PidTagInternetCodepage`, else `PidTagMessageCodepage`, else windows-1252.
//!
//! **Bounds.** A stream is read no further than the input's length, whatever size its directory
//! entry declares, and a stream that would need more is skipped. A property stream gives at most
//! [`MAX_PROPERTIES`] entries, and a message at most [`super::MAX_LIST`] recipients and
//! [`super::MAX_PARTS`] attachments. `cfb` stops a sector chain that loops or runs past the file
//! with an error, and an error skips only the stream or storage it was met in.
//!
//! **What it spends** (`rule:programs/memory-priority`): the decoded values of one message,
//! about the size of the file, held while `parse` builds the instance and freed after it.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "`parse` does not route a compound file here yet")
)]

pub(crate) mod rtf;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use encoding_rs::Encoding;

/// The first 8 bytes of every compound file. An RFC 5322 message cannot start with them.
pub(crate) const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The most entries one property stream gives. A stream of 16-byte entries is bounded by its size
/// already, and this is a second guard.
pub(crate) const MAX_PROPERTIES: usize = 10_000;

/// `PT_LONG`: a 32-bit signed integer.
pub(crate) const PT_LONG: u16 = 0x0003;
/// `PT_BOOLEAN`: 16 bits, nonzero is true.
pub(crate) const PT_BOOLEAN: u16 = 0x000B;
/// `PT_STRING8`: text in the message's code page.
pub(crate) const PT_STRING8: u16 = 0x001E;
/// `PT_UNICODE`: UTF-16LE text.
pub(crate) const PT_UNICODE: u16 = 0x001F;
/// `PT_SYSTIME`: a FILETIME, 100-nanosecond intervals since 1601-01-01 UTC.
pub(crate) const PT_SYSTIME: u16 = 0x0040;
/// `PT_BINARY`: bytes.
pub(crate) const PT_BINARY: u16 = 0x0102;

/// `PidTagInternetCodepage`: the code page of the message's text, first choice.
pub(crate) const INTERNET_CODEPAGE: u16 = 0x3FDE;
/// `PidTagMessageCodepage`: the code page of the message's text, second choice.
pub(crate) const MESSAGE_CODEPAGE: u16 = 0x3FFD;

/// The seconds between 1601-01-01 and 1970-01-01, both UTC.
const FILETIME_TO_UNIX: i64 = 11_644_473_600;

/// One property value, decoded by [`value`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Prop {
    /// `PT_UNICODE`, decoded.
    Text(String),
    /// `PT_STRING8`, as its bytes, without the trailing NUL. [`Props::text`] decodes it.
    Ansi(Vec<u8>),
    /// `PT_BINARY`.
    Binary(Vec<u8>),
    /// `PT_LONG`.
    Long(i32),
    /// `PT_BOOLEAN`.
    Bool(bool),
    /// `PT_SYSTIME`, as seconds since 1970-01-01 UTC.
    Time(i64),
}

/// `bytes` as a value of property type `kind`, or `None` for a type this reader does not read
/// or bytes too short for it. A fixed-size value is the start of its 8 bytes, and a variable-size
/// one is the whole value. Both forms of text lose their trailing NULs.
pub(crate) fn value(kind: u16, bytes: &[u8]) -> Option<Prop> {
    match kind {
        PT_LONG => Some(Prop::Long(i32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))),
        PT_BOOLEAN => Some(Prop::Bool(u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?) != 0)),
        PT_SYSTIME => {
            let ticks = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
            let seconds = i64::try_from(ticks / 10_000_000).ok()?;
            Some(Prop::Time(seconds - FILETIME_TO_UNIX))
        }
        PT_UNICODE => {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
            let end = units.iter().rposition(|&unit| unit != 0).map_or(0, |last| last + 1);
            Some(Prop::Text(String::from_utf16_lossy(&units[..end])))
        }
        PT_STRING8 => {
            let end = bytes.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1);
            Some(Prop::Ansi(bytes[..end].to_vec()))
        }
        PT_BINARY => Some(Prop::Binary(bytes.to_vec())),
        _ => None,
    }
}

/// The Windows code page `page` as an encoding, or `None` for a page this reader does not know.
pub(crate) fn code_page(page: i32) -> Option<&'static Encoding> {
    let label: &[u8] = match page {
        1252 | 20127 | 28591 => b"windows-1252",
        866 => b"ibm866",
        874 => b"windows-874",
        932 => b"shift_jis",
        936 => b"gbk",
        949 | 51949 => b"euc-kr",
        950 => b"big5",
        1200 => b"utf-16le",
        1201 => b"utf-16be",
        1250 => b"windows-1250",
        1251 => b"windows-1251",
        1253 => b"windows-1253",
        1254 => b"windows-1254",
        1255 => b"windows-1255",
        1256 => b"windows-1256",
        1257 => b"windows-1257",
        1258 => b"windows-1258",
        10000 => b"macintosh",
        20866 => b"koi8-r",
        21866 => b"koi8-u",
        28592 => b"iso-8859-2",
        28593 => b"iso-8859-3",
        28594 => b"iso-8859-4",
        28595 => b"iso-8859-5",
        28596 => b"iso-8859-6",
        28597 => b"iso-8859-7",
        28598 => b"iso-8859-8",
        28599 => b"windows-1254",
        28603 => b"iso-8859-13",
        28605 => b"iso-8859-15",
        38598 => b"iso-8859-8-i",
        50220..=50222 => b"iso-2022-jp",
        51932 => b"euc-jp",
        54936 => b"gb18030",
        65001 => b"utf-8",
        _ => return None,
    };
    Encoding::for_label(label)
}

/// `bytes` decoded with `encoding`, every malformed sequence replaced by U+FFFD.
pub(crate) fn decode(bytes: &[u8], encoding: &'static Encoding) -> String {
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

/// The properties of one object: a message, a recipient or an attachment, by property id.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Props(BTreeMap<u16, Prop>);

impl Props {
    /// The value of property `id`, if it was read.
    pub(crate) fn get(&self, id: u16) -> Option<&Prop> {
        self.0.get(&id)
    }

    /// `prop` as the value of property `id`, replacing what was there.
    pub(crate) fn insert(&mut self, id: u16, prop: Prop) {
        self.0.insert(id, prop);
    }

    /// The number of properties read.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Property `id` as text: `PT_UNICODE` as it is, `PT_STRING8` decoded with `encoding`.
    pub(crate) fn text(&self, id: u16, encoding: &'static Encoding) -> Option<String> {
        match self.get(id)? {
            Prop::Text(text) => Some(text.clone()),
            Prop::Ansi(bytes) => Some(decode(bytes, encoding)),
            _ => None,
        }
    }

    /// Property `id` as bytes, if it is `PT_BINARY`.
    pub(crate) fn binary(&self, id: u16) -> Option<&[u8]> {
        match self.get(id)? {
            Prop::Binary(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// Property `id` as a number, if it is `PT_LONG`.
    pub(crate) fn long(&self, id: u16) -> Option<i32> {
        match self.get(id)? {
            Prop::Long(number) => Some(*number),
            _ => None,
        }
    }

    /// Property `id` as seconds since 1970-01-01 UTC, if it is `PT_SYSTIME`.
    pub(crate) fn time(&self, id: u16) -> Option<i64> {
        match self.get(id)? {
            Prop::Time(seconds) => Some(*seconds),
            _ => None,
        }
    }

    /// Property `id` as a flag, if it is `PT_BOOLEAN`.
    pub(crate) fn boolean(&self, id: u16) -> Option<bool> {
        match self.get(id)? {
            Prop::Bool(flag) => Some(*flag),
            _ => None,
        }
    }
}

/// One attachment of a message: its properties, and the path of its storage, where an embedded
/// message is read from.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Attachment {
    /// The attachment's properties.
    pub props: Props,
    /// The attachment's storage in the compound file.
    pub storage: PathBuf,
}

/// One message storage, read: its own properties, its recipients and its attachments, each in
/// the order of its storage's number.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    /// The message's own properties.
    pub props: Props,
    /// One entry per recipient storage, at most [`super::MAX_LIST`].
    pub recipients: Vec<Props>,
    /// One entry per attachment storage, at most [`super::MAX_PARTS`].
    pub attachments: Vec<Attachment>,
}

impl Message {
    /// The encoding of the message's `PT_STRING8` values: the internet code page, else the
    /// message code page, else windows-1252. A code page this reader does not know is passed
    /// over.
    pub(crate) fn encoding(&self) -> &'static Encoding {
        [INTERNET_CODEPAGE, MESSAGE_CODEPAGE]
            .into_iter()
            .find_map(|id| self.props.long(id).and_then(code_page))
            .unwrap_or(encoding_rs::WINDOWS_1252)
    }
}

/// An open compound file over the bytes `parse` was given.
pub(crate) struct Compound<'a> {
    file: cfb::CompoundFile<Cursor<&'a [u8]>>,
    /// The input's length: no stream is read past it.
    limit: u64,
}

impl<'a> Compound<'a> {
    /// `raw` opened as a compound file, or `None` when it is not one.
    pub(crate) fn open(raw: &'a [u8]) -> Option<Self> {
        if !raw.starts_with(&SIGNATURE) {
            return None;
        }
        let file = cfb::CompoundFile::open(Cursor::new(raw)).ok()?;
        Some(Self { file, limit: raw.len() as u64 })
    }

    /// The whole stream at `path`, or `None` when it is missing, unreadable, or declares more
    /// bytes than the input has.
    pub(crate) fn stream(&mut self, path: &Path) -> Option<Vec<u8>> {
        let declared = self.file.entry(path).ok().filter(cfb::Entry::is_stream)?.len();
        if declared > self.limit {
            return None;
        }
        let stream = self.file.open_stream(path).ok()?;
        let mut bytes = Vec::with_capacity(usize::try_from(declared).ok()?);
        stream.take(self.limit).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    /// The names of the storages directly under `path` whose names start with `prefix`, in the
    /// order of their names, at most `cap`.
    fn storages(&self, path: &Path, prefix: &str, cap: usize) -> Vec<PathBuf> {
        let Ok(entries) = self.file.read_storage(path) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = entries
            .filter(|entry| entry.is_storage() && entry.name().starts_with(prefix))
            .map(|entry| entry.path().to_path_buf())
            .collect();
        found.sort();
        found.truncate(cap);
        found
    }

    /// The property stream of the storage at `path`, after a header of `header` bytes, with
    /// every value larger than 8 bytes read from its own stream.
    pub(crate) fn props(&mut self, path: &Path, header: usize) -> Props {
        let mut props = Props::default();
        let Some(stream) = self.stream(&path.join("__properties_version1.0")) else {
            return props;
        };
        let Some(entries) = stream.get(header..) else {
            return props;
        };
        for entry in entries.as_chunks::<16>().0.iter().take(MAX_PROPERTIES) {
            let kind = u16::from_le_bytes([entry[0], entry[1]]);
            let id = u16::from_le_bytes([entry[2], entry[3]]);
            let inline = &entry[8..16];
            let read = match kind {
                PT_STRING8 | PT_UNICODE | PT_BINARY => {
                    let name = format!("__substg1.0_{id:04X}{kind:04X}");
                    self.stream(&path.join(name)).and_then(|bytes| value(kind, &bytes))
                }
                _ => value(kind, inline),
            };
            if let Some(prop) = read {
                props.insert(id, prop);
            }
        }
        props
    }

    /// The message storage at `path`, whose property stream has a header of `header` bytes: 32
    /// at the root and 24 for an embedded message.
    pub(crate) fn message_at(&mut self, path: &Path, header: usize) -> Message {
        let props = self.props(path, header);
        let recipients = self
            .storages(path, "__recip_version1.0_#", super::MAX_LIST)
            .into_iter()
            .map(|storage| self.props(&storage, 8))
            .collect();
        let attachments = self
            .storages(path, "__attach_version1.0_#", super::MAX_PARTS)
            .into_iter()
            .map(|storage| Attachment { props: self.props(&storage, 8), storage })
            .collect();
        Message { props, recipients, attachments }
    }
}

/// The root message of the compound file `raw`, or `None` when `raw` is not a compound file.
pub(crate) fn message_of(raw: &[u8]) -> Option<Message> {
    let mut file = Compound::open(raw)?;
    Some(file.message_at(Path::new("/"), 32))
}

#[cfg(test)]
mod tests;
