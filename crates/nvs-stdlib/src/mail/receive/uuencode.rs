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
//! block's size, and the text without the block, charged to the request with the message. A body
//! with no line starting `begin ` is checked once and not copied.

/// A file a block gave: its name as written, repaired by `receive::file_name`, and its bytes.
pub(crate) struct File {
    pub name: Option<String>,
    pub data: Vec<u8>,
}

/// `text` with every block that checks out taken out, and the files those blocks give, at most
/// `room` of them. `None` when `text` has no such block, so the text stays as it is.
pub(crate) fn cut(text: &str, room: usize) -> Option<(String, Vec<File>)> {
    if room == 0 || !(text.starts_with("begin ") || text.contains("\nbegin ")) {
        return None;
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut kept = String::with_capacity(text.len());
    let mut files = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if files.len() < room
            && let Some((file, used)) = block(&lines[at..])
        {
            files.push(file);
            at += used;
            continue;
        }
        kept.push_str(lines[at]);
        at += 1;
    }
    (!files.is_empty()).then_some((kept, files))
}

/// The first block that checks out in the body of a part whose transfer encoding is uuencode,
/// or `None` when it has none.
pub(crate) fn decoded(body: &[u8]) -> Option<File> {
    let text = String::from_utf8_lossy(body);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    (0..lines.len()).find_map(|at| block(&lines[at..]).map(|(file, _)| file))
}

/// The block at the start of `lines` and how many lines it used, or `None` when the first line
/// does not begin one or any line of it does not check out.
fn block(lines: &[&str]) -> Option<(File, usize)> {
    let name = begin(bare(lines.first()?))?;
    let mut data = Vec::new();
    for (at, line) in lines.iter().enumerate().skip(1) {
        let line = bare(line);
        if matches!(line, "`" | " " | "") {
            return (lines.get(at + 1).map(|end| bare(end)) == Some("end"))
                .then(|| (File { name, data }, at + 2));
        }
        decode_line(line, &mut data)?;
    }
    None
}

/// The name a `begin <mode> <name>` line gives, repaired, or `None` inside the `Option` when
/// nothing is left of it. The outer `None` is a line that is not a `begin` line.
fn begin(line: &str) -> Option<Option<String>> {
    let rest = line.strip_prefix("begin ")?;
    let (mode, name) = rest.split_once(' ')?;
    let octal = (3..=4).contains(&mode.len()) && mode.bytes().all(|b| (b'0'..=b'7').contains(&b));
    (octal && !name.trim().is_empty()).then(|| super::file_name(name))
}

/// `line` without its line ending.
fn bare(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

/// The bytes of one data line appended to `out`, or `None` when the line does not check out.
fn decode_line(line: &str, out: &mut Vec<u8>) -> Option<()> {
    let bytes = line.as_bytes();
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
