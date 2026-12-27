//! Compressed RTF ([MS-OXRTFCP]) and the HTML an Outlook message carries inside RTF
//! ([MS-OXRTFEX]), for `PidTagRtfCompressed` (`rule:core-classes/mail-outlook`).
//!
//! **[`decompress`] checks the stream before it writes a byte.** The 16-byte header gives the
//! compressed size, the raw size, the type and a CRC. `MELA` is stored as it is, and `LZFu` is
//! compressed against a 4096-byte window that starts with a 207-byte preset dictionary. One
//! control byte and its 8 two-byte tokens write at most 136 bytes, so a raw size over 9 times the
//! compressed size is a lie, and that body is skipped before anything is allocated. A compressed
//! size past the input and a CRC that does not match skip the body too. Output stops at the raw
//! size.
//!
//! **[`html_of`] takes HTML out of RTF written with `\fromhtml1`.** The text of each
//! `{\*\htmltag ...}` group is HTML, and so is text outside every `\htmlrtf` region. Every other
//! destination is skipped, and so is RTF that is not from HTML: it is never converted to text.
//! `\par`, `\line`, `\tab`, `\'hh` (a byte in the `\ansicpg` code page) and `\uN` are read in
//! the HTML parts.
//!
//! **What it spends** (`rule:programs/memory-priority`): the decompressed RTF, at most 9 times
//! its stream, the HTML, which is shorter, and one [`Group`] per group that is open. The RTF is freed
//! when its HTML is taken out. Each of them asks the memory limit before it grows, and a refusal
//! gives no body.

use encoding_rs::Encoding;
use nvs_runtime::budget::{affords, affords_growth};

/// `compType` of a compressed stream.
const LZFU: u32 = u32::from_le_bytes(*b"LZFu");
/// `compType` of a stream stored as it is.
const MELA: u32 = u32::from_le_bytes(*b"MELA");

/// The preset dictionary's text before its line break.
const PRESET_HEAD: &[u8] = br"{\rtf1\ansi\mac\deff0\deftab720{\fonttbl;}{\f0\fnil \froman \fswiss \fmodern \fscript \fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\colortbl\red0\green0\blue0";
/// The preset dictionary's text after its line break.
const PRESET_TAIL: &[u8] = br"\par \pard\plain\f0\fs20\b\i\u\tab\tx";
/// The preset dictionary's length, where the first byte of output is written.
const PRESET_LEN: usize = 207;
const _: () = assert!(PRESET_HEAD.len() + 2 + PRESET_TAIL.len() == PRESET_LEN);

/// The window's size.
const WINDOW: usize = 4096;

/// The most raw bytes per compressed byte that a stream can honestly declare.
const MAX_RATIO: usize = 9;

/// The CRC-32 table of [MS-OXRTFCP] § 2.1.3.2, the reflected polynomial `0xEDB88320`.
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0u32;
    while i < 256 {
        let mut crc = i;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i as usize] = crc;
        i += 1;
    }
    table
};

/// The CRC of `bytes` as [MS-OXRTFCP] computes it: from 0, with no final inversion.
fn crc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |crc, &byte| {
        CRC_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8)
    })
}

/// The little-endian `u32` at `at` in `bytes`, as a `usize`.
fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// The RTF in `stream`, a `PidTagRtfCompressed` value, or `None` when its header lies or its CRC
/// does not match or the request cannot hold it.
pub(crate) fn decompress(stream: &[u8]) -> Option<Vec<u8>> {
    let header = stream.get(..16)?;
    let comp_size = word(header, 0);
    let raw_size = word(header, 4);
    let kind = u32::try_from(word(header, 8)).ok()?;
    let body = stream.get(16..comp_size.checked_add(4)?)?;
    match kind {
        MELA => super::super::copy_of(&body[..raw_size.min(body.len())]),
        LZFU => {
            if raw_size > comp_size.saturating_mul(MAX_RATIO) {
                return None;
            }
            if crc(body) != u32::try_from(word(header, 12)).ok()? {
                return None;
            }
            affords(raw_size).then(|| inflate(body, raw_size))
        }
        _ => None,
    }
}

/// `body`, an `LZFu` stream after its header, expanded to at most `raw_size` bytes.
fn inflate(body: &[u8], raw_size: usize) -> Vec<u8> {
    let mut window = [0u8; WINDOW];
    window[..PRESET_HEAD.len()].copy_from_slice(PRESET_HEAD);
    window[PRESET_HEAD.len()..PRESET_HEAD.len() + 2].copy_from_slice(b"\r\n");
    window[PRESET_HEAD.len() + 2..PRESET_LEN].copy_from_slice(PRESET_TAIL);
    let mut write = PRESET_LEN;
    let mut out = Vec::with_capacity(raw_size);
    let mut at = 0;
    while let Some(&control) = body.get(at) {
        at += 1;
        for bit in 0..8 {
            if out.len() >= raw_size {
                return out;
            }
            if control & (1 << bit) == 0 {
                let Some(&byte) = body.get(at) else {
                    return out;
                };
                at += 1;
                out.push(byte);
                window[write] = byte;
                write = (write + 1) % WINDOW;
                continue;
            }
            let Some(pair) = body.get(at..at + 2) else {
                return out;
            };
            at += 2;
            let token = usize::from(u16::from_be_bytes([pair[0], pair[1]]));
            let offset = token >> 4;
            if offset == write {
                return out;
            }
            for step in 0..(token & 0xF) + 2 {
                if out.len() >= raw_size {
                    return out;
                }
                let byte = window[(offset + step) % WINDOW];
                out.push(byte);
                window[write] = byte;
                write = (write + 1) % WINDOW;
            }
        }
    }
    out
}

/// The destinations whose text is never HTML, besides every `\*` one but `\htmltag`.
const SKIPPED: &[&[u8]] = &[
    b"fonttbl",
    b"colortbl",
    b"stylesheet",
    b"info",
    b"pict",
    b"object",
    b"listtable",
    b"listoverridetable",
    b"revtbl",
    b"rsidtbl",
    b"header",
    b"footer",
];

/// What one group reads, inherited by the groups inside it.
#[derive(Clone, Copy)]
struct Group {
    /// The group is a destination whose text is not HTML.
    skip: bool,
    /// The group is inside `{\*\htmltag ...}`, whose text is HTML.
    tag: bool,
    /// `\htmlrtf` is on: the text is RTF's own and not HTML.
    rtf_only: bool,
    /// The characters to skip after `\uN`, from `\ucN`.
    uc: usize,
}

/// The reader's state while it walks the RTF.
struct Walk {
    groups: Vec<Group>,
    group: Group,
    /// A `{` was just read, so the next control word may name the group's destination.
    opened: bool,
    /// `\*` was read since that `{`.
    starred: bool,
    /// `\fromhtml1` was read.
    from_html: bool,
    /// Characters still to skip after `\uN`.
    skip_chars: usize,
    encoding: &'static Encoding,
    /// Bytes waiting to be decoded with `encoding`.
    pending: Vec<u8>,
    html: String,
    /// The request could not hold more, so the walk ends with no HTML.
    refused: bool,
}

impl Walk {
    fn emits(&self) -> bool {
        !self.group.skip && (self.group.tag || !self.group.rtf_only)
    }

    /// `text` appended to the HTML where the request can hold it.
    fn push(&mut self, text: &str) {
        if affords_growth(self.html.len(), self.html.capacity(), text.len(), 1) {
            self.html.push_str(text);
        } else {
            self.refused = true;
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            let text = super::decode(&self.pending, self.encoding);
            self.push(&text);
            self.pending.clear();
        }
    }

    /// A `{`: the group in it starts with what this one reads.
    fn open(&mut self) {
        let (len, capacity) = (self.groups.len(), self.groups.capacity());
        if affords_growth(len, capacity, 1, size_of::<Group>()) {
            self.groups.push(self.group);
        } else {
            self.refused = true;
        }
        self.opened = true;
        self.starred = false;
    }

    /// One byte of text, after any `\uN` replacement it stands for.
    fn byte(&mut self, byte: u8) {
        if self.skip_chars > 0 {
            self.skip_chars -= 1;
        } else if self.emits() {
            if affords_growth(self.pending.len(), self.pending.capacity(), 1, 1) {
                self.pending.push(byte);
            } else {
                self.refused = true;
            }
        }
    }

    fn text(&mut self, text: &str) {
        if self.emits() {
            self.flush();
            self.push(text);
        }
    }

    /// The control word `name` with its parameter.
    fn control(&mut self, name: &[u8], param: Option<i32>) {
        if std::mem::take(&mut self.opened) {
            if std::mem::take(&mut self.starred) {
                if name == b"htmltag" {
                    self.group.tag = true;
                } else {
                    self.group.skip = true;
                }
            } else if SKIPPED.contains(&name) {
                self.group.skip = true;
            }
        }
        match name {
            b"fromhtml" => self.from_html |= param == Some(1),
            b"htmlrtf" => self.group.rtf_only = param != Some(0),
            b"ansicpg" => {
                if let Some(encoding) = param.and_then(super::code_page) {
                    self.flush();
                    self.encoding = encoding;
                }
            }
            b"uc" => self.group.uc = param.and_then(|n| usize::try_from(n).ok()).unwrap_or(1),
            b"u" => {
                let unit = param.map_or(0, |n| if n < 0 { n + 0x1_0000 } else { n });
                let char = u32::try_from(unit)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or('\u{FFFD}');
                self.text(char.encode_utf8(&mut [0; 4]));
                self.skip_chars = self.group.uc;
            }
            b"par" | b"line" => self.text("\r\n"),
            b"tab" => self.text("\t"),
            _ => {}
        }
    }
}

/// The HTML inside `rtf`, or `None` when `rtf` was not written from HTML (`\fromhtml1`) or the
/// request cannot hold it.
pub(crate) fn html_of(rtf: &[u8]) -> Option<String> {
    let start = Group {
        skip: false,
        tag: false,
        rtf_only: false,
        uc: 1,
    };
    let mut walk = Walk {
        groups: Vec::new(),
        group: start,
        opened: false,
        starred: false,
        from_html: false,
        skip_chars: 0,
        encoding: encoding_rs::WINDOWS_1252,
        pending: Vec::new(),
        html: String::new(),
        refused: false,
    };
    let mut at = 0;
    while let Some(&byte) = rtf.get(at) {
        if walk.refused {
            return None;
        }
        at += 1;
        match byte {
            b'{' => walk.open(),
            b'}' => {
                walk.opened = false;
                walk.skip_chars = 0;
                match walk.groups.pop() {
                    Some(outer) => walk.group = outer,
                    None => break,
                }
            }
            b'\\' => {
                let Some(&next) = rtf.get(at) else { break };
                if next.is_ascii_alphabetic() {
                    let name_start = at;
                    while rtf.get(at).is_some_and(u8::is_ascii_alphabetic) {
                        at += 1;
                    }
                    let name = &rtf[name_start..at];
                    let digits_start = at;
                    if rtf.get(at) == Some(&b'-') {
                        at += 1;
                    }
                    while rtf.get(at).is_some_and(u8::is_ascii_digit) {
                        at += 1;
                    }
                    let param = std::str::from_utf8(&rtf[digits_start..at])
                        .ok()
                        .and_then(|digits| digits.parse::<i32>().ok());
                    if rtf.get(at) == Some(&b' ') {
                        at += 1;
                    }
                    walk.control(name, param);
                    continue;
                }
                at += 1;
                match next {
                    b'*' => walk.starred = true,
                    b'\'' => {
                        let hex = rtf
                            .get(at..at + 2)
                            .and_then(|pair| std::str::from_utf8(pair).ok());
                        if let Some(value) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                            at += 2;
                            walk.opened = false;
                            walk.byte(value);
                        }
                    }
                    b'\r' | b'\n' => {
                        walk.opened = false;
                        walk.text("\r\n");
                    }
                    b'~' => {
                        walk.opened = false;
                        walk.text("\u{A0}");
                    }
                    b'\\' | b'{' | b'}' => {
                        walk.opened = false;
                        walk.byte(next);
                    }
                    _ => walk.opened = false,
                }
            }
            b'\r' | b'\n' | 0 => {}
            _ => {
                walk.opened = false;
                walk.byte(byte);
            }
        }
    }
    walk.flush();
    (walk.from_html && !walk.refused).then_some(walk.html)
}
