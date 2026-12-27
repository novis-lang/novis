//! uuencoded files in a received message: a block in the plain-text body, and a part sent with
//! the `x-uuencode` transfer encoding (`rule:core-classes/mail-receive`).
//!
//! Older mail programs put a file into the text itself, between a line `begin <mode> <name>` and
//! a line `end`. [`cut`] takes each such block out of the text and gives it as an attachment, and
//! [`decoded`] reads a part whose transfer encoding is uuencode.
//!
//! **A block is read only when every line of it checks out.** The mode is three or four octal
//! digits. Each data line starts with its length character, 0 to 45, has at least the
//! 4 × ⌈n ÷ 3⌉ characters it needs, and uses only `` ` `` and space to `_`. A zero-length line
//! (`` ` ``, a space or nothing) and `end` close the block. One bad line leaves the whole block
//! as text, so ordinary text that starts with "begin" is never cut.
//!
//! **What it spends** (`rule:programs/memory-priority`): the decoded file, three quarters of the
//! block's size, and the text without the block, charged to the request with the message. The file
//! asks the memory limit before it grows, and the lines are read in place, with no table of them. A
//! body with no line starting `begin ` is checked once and not copied.

use nvs_runtime::budget::affords_growth;

/// A file a block gave: its name as written, repaired by `receive::file_name`, and its bytes.
pub(crate) struct File {
    pub name: Option<String>,
    pub data: Vec<u8>,
}

/// `text` with every block that checks out taken out, and the files those blocks give, at most
/// `room` of them. `None` when `text` has no such block, so the text stays as it is. The caller asks
/// the memory limit for the copy of `text`.
pub(crate) fn cut(text: &str, room: usize) -> Option<(String, Vec<File>)> {
    if room == 0 || !(text.starts_with("begin ") || text.contains("\nbegin ")) {
        return None;
    }
    let mut kept = String::with_capacity(text.len());
    let mut files = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if files.len() < room
            && let Some((file, used)) = block(rest.as_bytes())
        {
            files.push(file);
            rest = &rest[used..];
            continue;
        }
        let (line, after) = rest.split_at(line_length(rest.as_bytes()));
        kept.push_str(line);
        rest = after;
    }
    (!files.is_empty()).then_some((kept, files))
}

/// The first block that checks out in the body of a part whose transfer encoding is uuencode,
/// or `None` when it has none.
pub(crate) fn decoded(body: &[u8]) -> Option<File> {
    let mut rest = body;
    while !rest.is_empty() {
        if let Some((file, _)) = block(rest) {
            return Some(file);
        }
        rest = &rest[line_length(rest)..];
    }
    None
}

/// The length of the first line of `text` with its line break.
fn line_length(text: &[u8]) -> usize {
    text.iter()
        .position(|&byte| byte == b'\n')
        .map_or(text.len(), |at| at + 1)
}

/// The block at the start of `text` and how many bytes it used, up to the end of a line. `None` when
/// the first line does not begin one, any line of it does not check out, or the request cannot hold
/// its file.
fn block(text: &[u8]) -> Option<(File, usize)> {
    let mut lines = text.split_inclusive(|&byte| byte == b'\n');
    let first = lines.next()?;
    let name = begin(bare(first))?;
    let mut used = first.len();
    let mut data = Vec::new();
    while let Some(line) = lines.next() {
        used += line.len();
        let line = bare(line);
        if matches!(line, b"`" | b" " | b"") {
            let end = lines.next()?;
            return (bare(end) == b"end").then(|| (File { name, data }, used + end.len()));
        }
        decode_line(line, &mut data)?;
    }
    None
}

/// The name a `begin <mode> <name>` line gives, repaired, or `None` inside the `Option` when
/// nothing is left of it. The outer `None` is a line that is not a `begin` line.
fn begin(line: &[u8]) -> Option<Option<String>> {
    let rest = line.strip_prefix(b"begin ")?;
    let space = rest.iter().position(|&byte| byte == b' ')?;
    let (mode, name) = (&rest[..space], &rest[space + 1..]);
    if !(3..=4).contains(&mode.len()) || !mode.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    let name = mail_parser::decoders::charsets::Charset::Utf8.decode(name);
    (!name.trim().is_empty()).then(|| super::file_name(&name))
}

/// `line` without its line ending.
fn bare(line: &[u8]) -> &[u8] {
    let end = line
        .iter()
        .rposition(|byte| !matches!(byte, b'\n' | b'\r'))
        .map_or(0, |last| last + 1);
    &line[..end]
}

/// The bytes of one data line appended to `out`, or `None` when the line does not check out or the
/// request cannot hold them.
fn decode_line(bytes: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let (&first, rest) = bytes.split_first()?;
    if !bytes
        .iter()
        .all(|&b| b == b'`' || (b' '..=b'_').contains(&b))
    {
        return None;
    }
    let count = usize::from(value(first));
    if count > 45 || rest.len() < count.div_ceil(3) * 4 {
        return None;
    }
    if !affords_growth(out.len(), out.capacity(), count.div_ceil(3) * 3, 1) {
        return None;
    }
    for group in rest.as_chunks::<4>().0.iter().take(count.div_ceil(3)) {
        let [a, b, c, d] = group.map(value);
        out.extend_from_slice(&[a << 2 | b >> 4, b << 4 | c >> 2, c << 6 | d]);
    }
    // The last group may carry one or two bytes past the count.
    let extra = count.div_ceil(3) * 3 - count;
    out.truncate(out.len() - extra);
    Some(())
}

/// The six bits a uuencode character stands for: `` ` `` is 0, as a space is.
fn value(character: u8) -> u8 {
    character.wrapping_sub(b' ') & 0x3F
}

#[cfg(test)]
mod tests;
