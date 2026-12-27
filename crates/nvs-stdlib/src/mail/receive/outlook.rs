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
//! **[`parsed`] maps a message to what an `.eml` gives.** A message that arrived over SMTP has
//! its transport headers, and they are parsed exactly as an `.eml`'s, so they decide every
//! header reader. The MAPI properties fill only what the headers lack, and a draft or an `.oft`
//! is read from them alone. The bodies are `PidTagHtml`, else the HTML inside the compressed RTF,
//! and `PidTagBody`. Only attachments by value are files in the message, so only they are read.
//!
//! **An embedded message is a `.msg` attachment.** [`Compound::embedded`] writes its storage out
//! as a compound file of its own, with the 32-byte header of a root message and the root's named
//! property mapping, so `parse` reads its bytes again as a forwarded `.eml` is read. A message
//! signed by Outlook (`IPM.Note.SMIME.MultipartSigned`) has its signed MIME entity as an
//! attachment, and that entity's bodies and attachments replace the message's own.
//!
//! **The value decoding is one function, [`value`],** which TNEF calls too, because a
//! `winmail.dat` carries the same property types in its own framing.
//!
//! **Text in either form reads the same.** `PT_UNICODE` is UTF-16LE. `PT_STRING8` is kept as its
//! bytes and decoded by [`Props::text`] with the message's code page: [`Message::encoding`] is
//! `PidTagInternetCodepage`, else `PidTagMessageCodepage`, else windows-1252.
//!
//! **Bounds.** A stream is read no further than the input's length, whatever size its directory
//! entry declares, and a stream that would need more is skipped. All reads of one file together
//! give at most [`MAX_REREAD`] times the input's length, however often its entries name one
//! stream, and a stream past that is skipped too. A property stream gives at most
//! [`MAX_PROPERTIES`] entries, and a message at most [`super::MAX_LIST`] recipients and
//! [`super::MAX_PARTS`] attachments. The root message is level 1 of [`super::MAX_DEPTH`], each
//! embedded message one more, and a message past the last level is left out of the attachment
//! that is written for the one above it. `cfb` stops a sector chain that loops or runs past the
//! file with an error, and an error skips only the stream or storage it was met in.
//!
//! **What it spends** (`rule:programs/memory-priority`): the decoded values of one message,
//! about the size of the file, held while `parse` builds the instance and freed after it. An
//! embedded message is one more copy of its own bytes, kept as its attachment's.
//!
//! **Each copy asks the memory limit first,** because a value may be larger decoded than in the
//! file, and a property of 16 bytes takes a larger entry. After a refusal the value is left out, and
//! the refusal ends the request ([`super::parse_within`]). It costs one comparison per value. The
//! directory and the sector tables of `cfb` ask through `cfb::growth`, which [`super::parse`]
//! sets, because an entry of 128 bytes takes several times that in memory.

pub(crate) mod rtf;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use encoding_rs::Encoding;
use nvs_runtime::budget::{affords, affords_growth};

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
/// one is the whole value. Both forms of text lose their trailing NULs. `None` also where the
/// request cannot hold the bytes.
pub(crate) fn value(kind: u16, bytes: &[u8]) -> Option<Prop> {
    match kind {
        PT_LONG => Some(Prop::Long(i32::from_le_bytes(
            bytes.get(..4)?.try_into().ok()?,
        ))),
        PT_BOOLEAN => Some(Prop::Bool(
            u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?) != 0,
        )),
        PT_SYSTIME => {
            let ticks = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
            let seconds = i64::try_from(ticks / 10_000_000).ok()?;
            Some(Prop::Time(seconds - FILETIME_TO_UNIX))
        }
        PT_UNICODE => {
            let units = bytes.as_chunks::<2>().0;
            let end = units
                .iter()
                .rposition(|unit| *unit != [0, 0])
                .map_or(0, |last| last + 1);
            Some(Prop::Text(decode(
                units[..end].as_flattened(),
                encoding_rs::UTF_16LE,
            )))
        }
        PT_STRING8 => {
            let end = bytes
                .iter()
                .rposition(|&byte| byte != 0)
                .map_or(0, |last| last + 1);
            super::copy_of(&bytes[..end]).map(Prop::Ansi)
        }
        PT_BINARY => super::copy_of(bytes).map(Prop::Binary),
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

/// `bytes` decoded with `encoding`, every malformed sequence replaced by U+FFFD. Empty where the
/// request cannot hold the text.
pub(crate) fn decode(bytes: &[u8], encoding: &'static Encoding) -> String {
    // Text that is UTF-8 already is copied as it is. Any other text gets a block for its longest
    // form at once, which is three times its bytes for a code page of one byte.
    let as_it_is = if encoding == encoding_rs::UTF_8 {
        std::str::from_utf8(bytes).is_ok()
    } else {
        encoding.is_ascii_compatible() && bytes.is_ascii()
    };
    let most = if as_it_is {
        bytes.len()
    } else {
        encoding
            .new_decoder_without_bom_handling()
            .max_utf8_buffer_length(bytes.len())
            .unwrap_or(usize::MAX)
    };
    if !affords(most) {
        return String::new();
    }
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

/// More than one node of the map in [`Props`] takes. An insert makes at most a few of them, and
/// most make none.
const PROPS_NODE: usize = 512;

/// The properties of one object: a message, a recipient or an attachment, by property id.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Props(BTreeMap<u16, Prop>);

impl Props {
    /// The value of property `id`, if it was read.
    pub(crate) fn get(&self, id: u16) -> Option<&Prop> {
        self.0.get(&id)
    }

    /// `prop` as the value of property `id`, replacing what was there. Nothing is inserted where the
    /// request cannot hold the entry.
    pub(crate) fn insert(&mut self, id: u16, prop: Prop) {
        if affords(PROPS_NODE) {
            self.0.insert(id, prop);
        }
    }

    /// The number of properties read.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The encoding of these properties' `PT_STRING8` values: the internet code page, else the
    /// message code page, else windows-1252. A code page this reader does not know is passed
    /// over.
    pub(crate) fn encoding(&self) -> &'static Encoding {
        [INTERNET_CODEPAGE, MESSAGE_CODEPAGE]
            .into_iter()
            .find_map(|id| self.long(id).and_then(code_page))
            .unwrap_or(encoding_rs::WINDOWS_1252)
    }

    /// Property `id` as text: `PT_UNICODE` as it is, `PT_STRING8` decoded with `encoding`.
    pub(crate) fn text(&self, id: u16, encoding: &'static Encoding) -> Option<String> {
        match self.get(id)? {
            Prop::Text(text) => affords(text.len()).then(|| text.clone()),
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

    /// Property `id` as a flag, if it is `PT_BOOLEAN`. No reader needs one yet, so only the
    /// tests read it.
    #[cfg(test)]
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
    /// The encoding of the message's `PT_STRING8` values, by [`Props::encoding`].
    pub(crate) fn encoding(&self) -> &'static Encoding {
        self.props.encoding()
    }
}

/// The bytes of a compound file being written. A write that the request cannot hold is an error, and
/// sets `refused`, because `cfb` closes a stream without telling whether its last write failed.
struct Growing<'a> {
    bytes: Cursor<Vec<u8>>,
    refused: &'a Cell<bool>,
}

impl Write for Growing<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let held = self.bytes.get_ref();
        let end = usize::try_from(self.bytes.position())
            .unwrap_or(usize::MAX)
            .saturating_add(buf.len());
        let more = end.saturating_sub(held.len());
        if self.refused.get() || !affords_growth(held.len(), held.capacity(), more, 1) {
            self.refused.set(true);
            return Err(io::Error::other(
                "the message does not fit in the request's memory limit",
            ));
        }
        self.bytes.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Growing<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.bytes.read(buf)
    }
}

impl Seek for Growing<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(to)
    }
}

/// A compound file being written in memory.
type Writer<'a> = cfb::CompoundFile<Growing<'a>>;

/// The property stream of every object.
const PROPERTIES: &str = "__properties_version1.0";
/// `PidTagAttachDataObject` as a storage: the message embedded in an attachment by method 5.
const EMBEDDED: &str = "__substg1.0_3701000D";
/// The root's named property mapping, which Outlook needs to open a file.
const NAMEID: &str = "__nameid_version1.0";
/// The most storages nested in one another that a copy follows. A real `.msg` nests two per
/// embedded message, so this bound is met only by a file written to exhaust the stack.
const MAX_NESTING: usize = 3 * super::MAX_DEPTH;

/// How many times the input's length all stream reads of one compound file may add up to. A
/// normal file reads each stream at most three times, and its small name mapping once more per
/// embedded message. A property list can name one stream 10,000 times, and streams can share
/// sectors, so without this bound a file of a few megabytes costs many gigabytes of copies.
const MAX_REREAD: u64 = 16;

/// What one lookup of a stream takes from the bytes [`MAX_REREAD`] allows, also where no stream has
/// the name: the size of a directory entry. A property list can name 10,000 streams that the file
/// does not have, and many storages can share one list.
const LOOKUP_COST: u64 = 128;

/// An open compound file over the bytes `parse` was given.
pub(crate) struct Compound<'a> {
    file: cfb::CompoundFile<Cursor<&'a [u8]>>,
    /// The input's length: no stream is read past it.
    limit: u64,
    /// How many more bytes the streams of this file may give, [`MAX_REREAD`] times the input at
    /// first.
    left: u64,
}

impl<'a> Compound<'a> {
    /// `raw` opened as a compound file, or `None` when it is not one.
    pub(crate) fn open(raw: &'a [u8]) -> Option<Self> {
        if !raw.starts_with(&SIGNATURE) {
            return None;
        }
        let file = cfb::CompoundFile::open(Cursor::new(raw)).ok()?;
        Some(Self {
            file,
            limit: raw.len() as u64,
            left: (raw.len() as u64).saturating_mul(MAX_REREAD),
        })
    }

    /// The whole stream at `path`, or `None` when it is missing, unreadable, or declares more
    /// bytes than the input has, than all reads of this file have left or than the request can
    /// hold. Each call takes [`LOOKUP_COST`] from what the reads have left.
    pub(crate) fn stream(&mut self, path: &Path) -> Option<Vec<u8>> {
        self.left = self.left.checked_sub(LOOKUP_COST)?;
        let declared = self
            .file
            .entry(path)
            .ok()
            .filter(cfb::Entry::is_stream)?
            .len();
        if declared > self.limit || declared > self.left {
            return None;
        }
        self.left -= declared;
        let stream = self.file.open_stream(path).ok()?;
        let declared = usize::try_from(declared).ok()?;
        if !affords(declared) {
            return None;
        }
        let mut bytes = Vec::with_capacity(declared);
        stream.take(self.limit).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    /// The names of the storages directly under `path` whose names start with `prefix`, in the
    /// order of their names, at most `cap`. None where the request cannot hold them all.
    fn storages(&self, path: &Path, prefix: &str, cap: usize) -> Vec<PathBuf> {
        let Ok(entries) = self.file.read_storage(path) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = Vec::new();
        for entry in entries {
            if !entry.is_storage() || !entry.name().starts_with(prefix) {
                continue;
            }
            if !affords_growth(found.len(), found.capacity(), 1, size_of::<PathBuf>())
                || !affords(entry.path().as_os_str().len())
            {
                return Vec::new();
            }
            found.push(entry.path().to_path_buf());
        }
        found.sort();
        found.truncate(cap);
        found
    }

    /// The property stream of the storage at `path`, after a header of `header` bytes, with
    /// every value larger than 8 bytes read from its own stream.
    pub(crate) fn props(&mut self, path: &Path, header: usize) -> Props {
        let mut props = Props::default();
        let Some(stream) = self.stream(&path.join(PROPERTIES)) else {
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
                    self.stream(&path.join(name))
                        .and_then(|bytes| value(kind, &bytes))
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
            .map(|storage| Attachment {
                props: self.props(&storage, 8),
                storage,
            })
            .collect();
        Message {
            props,
            recipients,
            attachments,
        }
    }

    /// The message embedded in `attachment` as a received `.msg` file, or `None` when the
    /// attachment has none or the message would be past level [`super::MAX_DEPTH`]. `level` is
    /// the embedded message's own level, the root being 1.
    ///
    /// Its name is its subject plus `.msg`, repaired by [`super::file_name`], and `message.msg`
    /// when the subject gives no name.
    fn embedded(&mut self, attachment: &Attachment, level: usize) -> Option<super::Received> {
        if level > super::MAX_DEPTH {
            return None;
        }
        let storage = attachment.storage.join(EMBEDDED);
        if !self.file.is_storage(&storage) {
            return None;
        }
        let props = self.props(&storage, 24);
        let data = self.rebuilt(&storage, level)?;
        let name = props
            .text(SUBJECT, props.encoding())
            .and_then(|subject| super::file_name(&format!("{}.msg", subject.trim())))
            .filter(|name| name != ".msg")
            .unwrap_or_else(|| "message.msg".to_owned());
        Some(super::Received {
            name: Some(name),
            media_type: "application/vnd.ms-outlook".to_owned(),
            data,
            content_id: None,
        })
    }

    /// The message storage at `storage`, of level `level`, written as a standalone compound file:
    /// every stream and storage under it, the root's named property mapping, and the property
    /// stream's header grown from the 24 bytes of an embedded message to the 32 of a root one.
    /// `None` where the request cannot hold the copy.
    fn rebuilt(&mut self, storage: &Path, level: usize) -> Option<Vec<u8>> {
        let refused = Cell::new(false);
        let written = Growing {
            bytes: Cursor::new(Vec::new()),
            refused: &refused,
        };
        let mut out = Writer::create_with_version(cfb::Version::V3, written).ok()?;
        let root = Path::new("/");
        self.copied(storage, root, &mut out, level, 0, &refused);
        let nameid = root.join(NAMEID);
        if !refused.get() && self.file.is_storage(&nameid) && out.create_storage(&nameid).is_ok() {
            self.copied(&nameid, &nameid, &mut out, level, 1, &refused);
        }
        if refused.get() || cfb::growth::refused() {
            return None;
        }
        out.flush().ok()?;
        Some(out.into_inner().bytes.into_inner())
    }

    /// Every stream and storage under `from`, written under `to` in `out`. `level` is the level
    /// of the message `from` belongs to, and `nesting` the storages above `from` in the copy.
    ///
    /// A message storage past level [`super::MAX_DEPTH`] is left out, and so is a storage past
    /// [`MAX_NESTING`]. A stream that cannot be read is skipped. The property stream at the top
    /// of the copy gets the 32-byte header of a root message. The copy stops where `refused` is
    /// set, and `out` is then not used again.
    fn copied(
        &mut self,
        from: &Path,
        to: &Path,
        out: &mut Writer<'_>,
        level: usize,
        nesting: usize,
        refused: &Cell<bool>,
    ) {
        let Ok(entries) = self.file.read_storage(from) else {
            return;
        };
        let mut names: Vec<(String, bool)> = Vec::new();
        for entry in entries {
            if !affords_growth(
                names.len(),
                names.capacity(),
                1,
                size_of::<(String, bool)>(),
            ) || !affords(entry.name().len())
            {
                refused.set(true);
                return;
            }
            names.push((entry.name().to_owned(), entry.is_storage()));
        }
        for (name, is_storage) in names {
            if cfb::growth::refused() {
                refused.set(true);
            }
            if refused.get() {
                return;
            }
            let (source, target) = (from.join(&name), to.join(&name));
            if is_storage {
                let inner = if name == EMBEDDED { level + 1 } else { level };
                if inner > super::MAX_DEPTH
                    || nesting >= MAX_NESTING
                    || out.create_storage(&target).is_err()
                {
                    continue;
                }
                self.copied(&source, &target, out, inner, nesting + 1, refused);
                continue;
            }
            let Some(bytes) = self.stream(&source) else {
                continue;
            };
            let (header, rest) = match bytes.split_at_checked(24) {
                Some((header, rest)) if nesting == 0 && name == PROPERTIES => (header, rest),
                _ => (&[][..], bytes.as_slice()),
            };
            if let Ok(mut stream) = out.create_stream(&target) {
                // Only a refusal fails a write to memory, and `refused` keeps it.
                if !header.is_empty() {
                    let _ = stream.write_all(header);
                    let _ = stream.write_all(&[0; 8]);
                }
                let _ = stream.write_all(rest);
            }
        }
    }
}

/// The root message of the compound file `raw`, or `None` when `raw` is not a compound file.
/// [`parsed`] keeps the file open to write embedded messages, so only the tests read this.
#[cfg(test)]
pub(crate) fn message_of(raw: &[u8]) -> Option<Message> {
    let mut file = Compound::open(raw)?;
    Some(file.message_at(Path::new("/"), 32))
}

/// `PidTagTransportMessageHeaders`: the headers of a message that arrived over SMTP.
const TRANSPORT_HEADERS: u16 = 0x007D;
/// `PidTagMessageClass`, such as `IPM.Note`.
const MESSAGE_CLASS: u16 = 0x001A;
/// The message class of a message signed by Outlook, whose attachment is the signed MIME entity.
const SIGNED_CLASS: &str = "IPM.Note.SMIME.MultipartSigned";
/// The message class of an opaque S/MIME message, whose attachment is a CMS ContentInfo.
const OPAQUE_CLASS: &str = "IPM.Note.SMIME";
/// `PidTagSubject`.
const SUBJECT: u16 = 0x0037;
/// `PidTagInternetMessageId`.
const MESSAGE_ID: u16 = 0x1035;
/// `PidTagInReplyToId`.
const IN_REPLY_TO: u16 = 0x1042;
/// `PidTagInternetReferences`.
const REFERENCES: u16 = 0x1039;
/// `PidTagClientSubmitTime`, then `PidTagMessageDeliveryTime`: the date, first choice first.
const DATES: [u16; 2] = [0x0039, 0x0E06];
/// `PidTagSentRepresentingName`, then `PidTagSenderName`.
const SENDER_NAMES: [u16; 2] = [0x0042, 0x0C1A];
/// `PidTagBody`.
const BODY: u16 = 0x1000;
/// `PidTagHtml`.
const HTML: u16 = 0x1013;
/// `PidTagRtfCompressed`.
const RTF_COMPRESSED: u16 = 0x1009;
/// `PidTagRecipientType`: 1 is `To`, 2 is `Cc`, 3 is `Bcc`.
const RECIPIENT_TYPE: u16 = 0x0C15;
/// `PidTagDisplayName` of a recipient.
const RECIPIENT_NAME: u16 = 0x3001;
/// `PidTagSmtpAddress` of a recipient.
const RECIPIENT_SMTP: u16 = 0x39FE;
/// `PidTagAddressType` and `PidTagEmailAddress` of a recipient.
const RECIPIENT_ADDRESS: (u16, u16) = (0x3002, 0x3003);
/// `PidTagAttachMethod`: 1 is by value, the one form this reader reads.
const ATTACH_METHOD: u16 = 0x3705;
/// `PidTagAttachDataBinary`.
const ATTACH_DATA: u16 = 0x3701;
/// `PidTagAttachLongFilename`, then `PidTagAttachFilename`.
const ATTACH_NAMES: [u16; 2] = [0x3707, 0x3704];
/// `PidTagAttachMimeTag`.
const ATTACH_TYPE: u16 = 0x370E;
/// `PidTagAttachContentId`.
const ATTACH_CONTENT_ID: u16 = 0x3712;

/// The compound file `raw` read as a message, into what `parse` reads from an `.eml`.
///
/// The transport headers, when the message has them, are parsed as an `.eml`'s headers are, and
/// decide every header reader. The MAPI properties fill only what they lack. A compound file
/// that is not a message, such as a `.doc`, has no properties and is an empty message.
///
/// An embedded message is a `.msg` attachment, by [`Compound::embedded`]. A message of class
/// [`SIGNED_CLASS`] takes its bodies and attachments from its signed MIME entity, when that
/// entity parses.
pub(crate) fn parsed(raw: &[u8]) -> super::Parsed {
    let Some(mut file) = Compound::open(raw) else {
        return super::Parsed::default();
    };
    let message = file.message_at(Path::new("/"), 32);
    let encoding = message.encoding();
    let props = &message.props;
    let text = |id: u16| props.text(id, encoding).filter(|text| !text.is_empty());
    let block = text(TRANSPORT_HEADERS)
        .filter(|headers| affords(headers.len() + 4))
        .map(|headers| {
            let mut block = String::with_capacity(headers.len() + 4);
            block.push_str(headers.trim_end());
            block.push_str("\r\n\r\n");
            block
        });
    let mime = block
        .as_deref()
        .and_then(|block| super::mime_parser().parse(block.as_bytes()));
    let root = mime.as_ref().map(mail_parser::Message::root);
    let mut parsed = root.as_ref().map(super::headed).unwrap_or_default();
    if parsed.subject.is_empty() {
        parsed.subject = text(SUBJECT).unwrap_or_default();
    }
    if parsed.message_id.is_none() {
        parsed.message_id = text(MESSAGE_ID).as_deref().and_then(super::bare_id);
    }
    if parsed.in_reply_to.is_none() {
        parsed.in_reply_to = text(IN_REPLY_TO).as_deref().and_then(super::bare_id);
    }
    if parsed.references.is_empty() {
        parsed.references = text(REFERENCES)
            .map(|ids| id_list(&ids))
            .unwrap_or_default();
    }
    if parsed.from.is_none() {
        parsed.from = sender(props, encoding);
    }
    if parsed.to.is_empty() && parsed.cc.is_empty() {
        (parsed.to, parsed.cc) = recipients(&message.recipients, encoding);
    }
    if parsed.date.is_none() {
        parsed.date = DATES
            .into_iter()
            .find_map(|id| props.time(id))
            .and_then(date_of);
    }
    (parsed.html, parsed.text) = bodies(props, encoding);
    for attachment in &message.attachments {
        let read = match attachment.props.long(ATTACH_METHOD) {
            Some(5) => file.embedded(attachment, 2),
            _ => by_value(&attachment.props, encoding),
        };
        parsed.attachments.extend(read);
    }
    let class = text(MESSAGE_CLASS).unwrap_or_default();
    let class = class.trim();
    if class.eq_ignore_ascii_case(SIGNED_CLASS) {
        signed_content(&mut parsed);
    } else if class.eq_ignore_ascii_case(OPAQUE_CLASS) {
        opaque_content(&mut parsed);
    }
    parsed.classified = super::classify::classified(
        root.as_ref(),
        &parsed.headers,
        parsed.in_reply_to.as_deref(),
        &parsed.references,
        &parsed.to,
    );
    // A `.msg` has no MIME parts, so a delivery report's recipients are not in it.
    parsed.classified.report = None;
    parsed
}

/// The HTML and the plain text body of a message's properties, as a `.msg` and a `winmail.dat`
/// both give them. The HTML is `PidTagHtml`, else the HTML inside the compressed RTF, and the
/// text is `PidTagBody`. An empty body is `None`.
pub(crate) fn bodies(
    props: &Props,
    encoding: &'static Encoding,
) -> (Option<String>, Option<String>) {
    let html = props
        .text(HTML, encoding)
        .or_else(|| props.binary(HTML).map(|bytes| decode(bytes, encoding)))
        .filter(|html| !html.is_empty())
        .or_else(|| {
            let rtf = rtf::decompress(props.binary(RTF_COMPRESSED)?)?;
            rtf::html_of(&rtf)
        });
    let text = props.text(BODY, encoding).filter(|text| !text.is_empty());
    (html, text)
}

/// The bodies and attachments of `parsed` replaced by those of the signed MIME entity among its
/// attachments: the first one that parses as a `multipart/signed` message. Without one, `parsed`
/// stays as it is.
fn signed_content(parsed: &mut super::Parsed) {
    let parser = super::mime_parser();
    let entity = parsed.attachments.iter().find_map(|attachment| {
        let entity = parser.parse(&attachment.data)?;
        let root = entity.root();
        let kind = root.content_type()?;
        let signed = kind.ctype().eq_ignore_ascii_case("multipart")
            && kind
                .subtype()
                .is_some_and(|sub| sub.eq_ignore_ascii_case("signed"));
        signed.then(|| super::bodied(&root, 2))
    });
    if let Some((text, html, attachments)) = entity {
        (parsed.text, parsed.html, parsed.attachments) = (text, html, attachments);
    }
}

/// The bodies and attachments of `parsed` replaced by the content of the first attachment that
/// is an opaque S/MIME signed message ([`super::smime::content`]). An encrypted message has
/// none, so `parsed` stays as it is.
fn opaque_content(parsed: &mut super::Parsed) {
    let parser = super::mime_parser().max_depth(super::MAX_DEPTH - 1);
    let entity = parsed.attachments.iter().find_map(|attachment| {
        let content = super::smime::content(&attachment.data)?;
        let entity = parser.parse(&content)?;
        Some(super::bodied(&entity.root(), 2))
    });
    if let Some((text, html, attachments)) = entity {
        (parsed.text, parsed.html, parsed.attachments) = (text, html, attachments);
    }
}

/// The ids of a `References` value, each without its angle brackets, at most
/// [`super::MAX_LIST`].
fn id_list(written: &str) -> Vec<String> {
    written
        .split(|each: char| each.is_whitespace() || each == ',')
        .filter_map(super::bare_id)
        .take(super::MAX_LIST)
        .collect()
}

/// `address` when the address type `kind` of the same object is `SMTP`.
fn smtp(props: &Props, (kind, address): (u16, u16), encoding: &'static Encoding) -> Option<String> {
    props
        .text(kind, encoding)
        .filter(|kind| kind.trim().eq_ignore_ascii_case("SMTP"))
        .and_then(|_| props.text(address, encoding))
}

/// The sender as the `From` header names it: the sent-representing sender's SMTP address, then
/// the sender's, and the first name of [`SENDER_NAMES`]. `None` when no address is a received
/// address, such as an Exchange address alone.
fn sender(props: &Props, encoding: &'static Encoding) -> Option<super::Mailbox> {
    let address = [
        props.text(0x5D02, encoding),
        smtp(props, (0x0064, 0x0065), encoding),
        props.text(0x5D01, encoding),
        smtp(props, (0x0C1E, 0x0C1F), encoding),
    ]
    .into_iter()
    .flatten()
    .map(|address| address.trim().to_owned())
    .find(|address| super::is_address(address))?;
    let name = SENDER_NAMES
        .into_iter()
        .find_map(|id| props.text(id, encoding).filter(|name| !name.is_empty()))
        .unwrap_or_default();
    Some(super::Mailbox { address, name })
}

/// The `To` and `Cc` recipients of the recipient table, each by its SMTP address. A recipient
/// with none, such as an Exchange address alone, is left out, and `Bcc` is not read.
fn recipients(
    table: &[Props],
    encoding: &'static Encoding,
) -> (Vec<super::Mailbox>, Vec<super::Mailbox>) {
    let (mut to, mut cc) = (Vec::new(), Vec::new());
    for recipient in table {
        // The high bits are flags, such as `0x10000000` for a recipient already sent to.
        let list = match recipient
            .long(RECIPIENT_TYPE)
            .map(|kind| kind & 0x0FFF_FFFF)
        {
            Some(1) => &mut to,
            Some(2) => &mut cc,
            _ => continue,
        };
        let address = [
            recipient.text(RECIPIENT_SMTP, encoding),
            smtp(recipient, RECIPIENT_ADDRESS, encoding),
        ]
        .into_iter()
        .flatten()
        .map(|address| address.trim().to_owned())
        .find(|address| super::is_address(address));
        if let Some(address) = address {
            let name = recipient.text(RECIPIENT_NAME, encoding).unwrap_or_default();
            list.push(super::Mailbox { address, name });
        }
    }
    (to, cc)
}

/// `seconds` since 1970-01-01 UTC as a `Date` in UTC, or `None` outside the years 1900 to 3000.
fn date_of(seconds: i64) -> Option<(mail_parser::DateTime, i32)> {
    let at = mail_parser::DateTime::from_timestamp(seconds);
    (1900..=3000).contains(&at.year).then_some((at, 0))
}

/// An attachment by value as a received attachment, or `None` for any other method or one with
/// no data. A hidden attachment is kept, because an inline image is hidden.
pub(crate) fn by_value(props: &Props, encoding: &'static Encoding) -> Option<super::Received> {
    if props.long(ATTACH_METHOD) != Some(1) {
        return None;
    }
    let data = super::copy_of(props.binary(ATTACH_DATA)?)?;
    let name = ATTACH_NAMES.into_iter().find_map(|id| {
        props
            .text(id, encoding)
            .as_deref()
            .and_then(super::file_name)
    });
    let media_type = props
        .text(ATTACH_TYPE, encoding)
        .and_then(|written| super::super::parts::type_name(written.trim()))
        .unwrap_or_else(|| crate::mime::detect_media(&data).media_type().to_owned());
    let content_id = props
        .text(ATTACH_CONTENT_ID, encoding)
        .as_deref()
        .and_then(super::bare_id);
    Some(super::Received {
        name,
        media_type,
        data,
        content_id,
    })
}

#[cfg(test)]
mod tests;
