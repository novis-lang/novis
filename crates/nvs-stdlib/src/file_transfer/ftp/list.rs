//! The three listing forms an FTP server sends: `MLSD` and `MLST` facts (RFC 3659), the Unix
//! `ls -l` form and the DOS form IIS sends (`rule:core-classes/file-transfer`).
//!
//! Each parser reads one line and returns an [`Item`], or `None` for a line in no form it knows.
//! [`listing`] reads a whole `LIST` reply and counts the lines it skipped, so a test sees them.
//!
//! **A name is read as the server wrote it.** It is the rest of the line after the last fact or
//! column, spaces included, and a name starting with `-` is a name. A byte that is not UTF-8 is
//! replaced with U+FFFD, since an [`Item`]'s name is a string.
//!
//! **A time with no zone is read as UTC.** `MLSD`'s `modify` fact is UTC by RFC 3659. The Unix
//! and DOS forms carry the server's local time and no zone, so the time a program reads is off by
//! the server's offset. A Unix line with no year is in the last twelve months: a date later than
//! a day from now is read as last year, as `ls` prints it.

use std::time::{Duration, SystemTime};

use super::super::{Item, Kind};

/// A `LIST` reply: the items in it, and how many lines were in no known form.
#[derive(Debug, Default)]
pub(super) struct Listing {
    pub(super) items: Vec<Item>,
    pub(super) skipped: usize,
}

impl Listing {
    /// Reads one line of a `LIST` reply in the Unix or DOS form, without `.` and `..`. A `total`
    /// line is no item and is not counted as skipped.
    pub(super) fn line(&mut self, raw: &[u8], now: SystemTime) {
        let line = String::from_utf8_lossy(raw);
        if line.trim().is_empty() || line.starts_with("total ") {
            return;
        }
        match unix_line(&line, now).or_else(|| dos_line(&line)) {
            Some(item) if item.name == "." || item.name == ".." => {}
            Some(item) => self.items.push(item),
            None => self.skipped += 1,
        }
    }
}

/// Every line of a `LIST` reply, read by [`Listing::line`].
pub(super) fn listing(lines: &[Vec<u8>], now: SystemTime) -> Listing {
    let mut out = Listing::default();
    for raw in lines {
        out.line(raw, now);
    }
    out
}

/// One `MLSD` line or the fact line of an `MLST` reply: `fact=value;fact=value; name`. `None` for
/// a line with no name, and for the `cdir` and `pdir` entries, which are the folder and its parent.
pub(super) fn fact_line(raw: &[u8]) -> Option<Item> {
    let line = String::from_utf8_lossy(raw);
    let line = line.strip_prefix(' ').unwrap_or(&line);
    let (facts, name) = line.split_once(' ')?;
    if name.is_empty() {
        return None;
    }
    let mut item = Item {
        name: last_part(name).to_owned(),
        kind: Kind::Other,
        size: None,
        modified: None,
        permissions: None,
    };
    let mut kind = None;
    for fact in facts.split(';').filter(|fact| !fact.is_empty()) {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "type" => kind = Some(value.to_ascii_lowercase()),
            "size" => item.size = value.parse().ok(),
            "modify" => item.modified = timestamp(value),
            "unix.mode" => item.permissions = u32::from_str_radix(value, 8).ok(),
            _ => {}
        }
    }
    item.kind = match kind.as_deref() {
        Some("cdir" | "pdir") => return None,
        Some("file") => Kind::File,
        Some("dir") => Kind::Directory,
        Some(other) if other.starts_with("os.unix=slink") || other == "os.unix=symlink" => {
            Kind::Link
        }
        _ => Kind::Other,
    };
    if item.kind != Kind::File {
        item.size = None;
    }
    Some(item)
}

/// `name`'s last part: an `MLST` reply names the whole path it was asked for.
fn last_part(name: &str) -> &str {
    name.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(name)
}

/// The instant a `YYYYMMDDHHMMSS` time names, with an optional `.sss` fraction, in UTC: the form
/// of `MLSD`'s `modify` fact and of an `MDTM` reply.
pub(super) fn timestamp(text: &str) -> Option<SystemTime> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.len() != 14 || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| whole[range].parse::<u32>().ok();
    let year = i64::from(number(0..4)?);
    let at = instant(
        year,
        number(4..6)?,
        number(6..8)?,
        number(8..10)?,
        number(10..12)?,
        number(12..14)?,
    )?;
    let millis = fraction
        .get(..fraction.len().min(3))
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|digits| format!("{digits:0<3}").parse::<u64>().ok())
        .unwrap_or(0);
    Some(at + Duration::from_millis(millis))
}

/// `at` in the `YYYYMMDDHHMMSS` form `MFMT` takes, in UTC.
pub(super) fn written_time(at: SystemTime) -> String {
    let seconds = match at.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    };
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The instant of a date and time in UTC, `None` for a field out of its range, a time before
/// 1970, or a year past 9999. A Unix listing line's year column can be any number, and the bound
/// keeps the arithmetic below from overflowing.
fn instant(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<SystemTime> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + i64::from(hour * 3600 + minute * 60 + second);
    let seconds = u64::try_from(seconds).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

/// The days from 1970-01-01 to a date in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let month = i64::from(month);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + i64::from(day) - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

/// The date of a count of days from 1970-01-01: [`days_from_civil`] read back.
fn civil(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_cycle = days - era * 146_097;
    let of_era = (of_cycle - of_cycle / 1460 + of_cycle / 36_524 - of_cycle / 146_096) / 365;
    let of_year = of_cycle - (365 * of_era + of_era / 4 - of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = of_era + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

/// The year `now` is in, in UTC.
fn year_of(now: SystemTime) -> i64 {
    let seconds = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |after| i64::try_from(after.as_secs()).unwrap_or(0));
    civil(seconds.div_euclid(86_400)).0
}

/// The number of a three-letter month name, in any case.
fn month_of(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = word.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|month| *month == lower)
        .and_then(|at| u32::try_from(at + 1).ok())
}

/// The words of `line` with the byte offset each one ends at.
fn words(line: &str) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, character) in line.char_indices() {
        match (character == ' ' || character == '\t', start) {
            (true, Some(from)) => {
                out.push((&line[from..at], at));
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
    }
    if let Some(from) = start {
        out.push((&line[from..], line.len()));
    }
    out
}

/// One line of the Unix `ls -l` form:
/// `drwxr-xr-x  2 owner group 4096 Jan  2 03:04 name`, with or without the group, and a year in
/// place of the time for an older file. A link's ` -> target` is not part of its name.
fn unix_line(line: &str, now: SystemTime) -> Option<Item> {
    let words = words(line);
    let (mode, _) = *words.first()?;
    if mode.len() < 10 {
        return None;
    }
    let kind = match mode.as_bytes()[0] {
        b'-' => Kind::File,
        b'd' => Kind::Directory,
        b'l' => Kind::Link,
        b'b' | b'c' | b'p' | b's' => Kind::Other,
        _ => return None,
    };
    // `get`: byte 10 may fall inside a character that is not ASCII.
    let permissions = permission_bits(mode.get(1..10)?)?;
    // The month is found by its name: the columns before it differ between servers.
    let at = (3..words.len().saturating_sub(3)).find(|&at| {
        month_of(words[at].0).is_some() && words[at - 1].0.bytes().all(|byte| byte.is_ascii_digit())
    })?;
    let size = words[at - 1].0.parse::<u64>().ok()?;
    let month = month_of(words[at].0)?;
    let day = words[at + 1].0.parse::<u32>().ok()?;
    let (clock, clock_end) = words[at + 2];
    let modified = if let Some((hour, minute)) = clock.split_once(':') {
        let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
        let this_year = year_of(now);
        let guess = instant(this_year, month, day, hour, minute, 0)?;
        if guess > now + Duration::from_secs(86_400) {
            instant(this_year - 1, month, day, hour, minute, 0)
        } else {
            Some(guess)
        }
    } else {
        instant(clock.parse().ok()?, month, day, 0, 0, 0)
    };
    // One space separates the time from the name, and every byte after it is the name.
    let mut name = line.get(clock_end + 1..)?;
    if kind == Kind::Link {
        name = name.split_once(" -> ").map_or(name, |(link, _)| link);
    }
    if name.is_empty() {
        return None;
    }
    Some(Item {
        name: name.to_owned(),
        kind,
        size: (kind == Kind::File).then_some(size),
        modified,
        permissions: Some(permissions),
    })
}

/// The bits of `rwxr-xr-x`, with `s`, `S`, `t` and `T` read as `ls` writes them.
fn permission_bits(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    let mut bits = 0_u32;
    for (group, shift) in [(0_usize, 6_u32), (3, 3), (6, 0)] {
        let [read, write, run] = [bytes[group], bytes[group + 1], bytes[group + 2]];
        if !matches!(read, b'r' | b'-') || !matches!(write, b'w' | b'-') {
            return None;
        }
        let special = match group {
            0 => 0o4000,
            3 => 0o2000,
            _ => 0o1000,
        };
        bits |= u32::from(read == b'r') << (shift + 2);
        bits |= u32::from(write == b'w') << (shift + 1);
        bits |= match run {
            b'x' => 1 << shift,
            b'-' => 0,
            b's' | b't' => (1 << shift) | special,
            b'S' | b'T' => special,
            _ => return None,
        };
    }
    Some(bits)
}

/// One line of the DOS form: `01-02-24  03:04PM       <DIR>          name` or
/// `01-02-2024  03:04PM  1234 name`. The name is everything after the size column.
fn dos_line(line: &str) -> Option<Item> {
    let words = words(line);
    if words.len() < 4 {
        return None;
    }
    let mut date = words[0].0.split('-');
    let (month, day, year) = (date.next()?, date.next()?, date.next()?);
    let (month, day) = (month.parse::<u32>().ok()?, day.parse::<u32>().ok()?);
    let year = match year.len() {
        2 => {
            let short = year.parse::<i64>().ok()?;
            if short < 70 {
                2000 + short
            } else {
                1900 + short
            }
        }
        4 => year.parse::<i64>().ok()?,
        _ => return None,
    };
    let clock = words[1].0.to_ascii_uppercase();
    let (clock, afternoon) = if let Some(rest) = clock.strip_suffix("PM") {
        (rest.to_owned(), Some(true))
    } else if let Some(rest) = clock.strip_suffix("AM") {
        (rest.to_owned(), Some(false))
    } else {
        (clock, None)
    };
    let (hour, minute) = clock.split_once(':')?;
    let (mut hour, minute) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
    match afternoon {
        Some(true) if hour < 12 => hour += 12,
        Some(false) if hour == 12 => hour = 0,
        _ => {}
    }
    let (column, column_end) = words[2];
    let (kind, size) = if column.eq_ignore_ascii_case("<DIR>") {
        (Kind::Directory, None)
    } else {
        (Kind::File, Some(column.parse::<u64>().ok()?))
    };
    let name = line.get(column_end..)?.trim_start_matches([' ', '\t']);
    if name.is_empty() {
        return None;
    }
    Some(Item {
        name: name.to_owned(),
        kind,
        size,
        modified: instant(year, month, day, hour, minute, 0),
        permissions: None,
    })
}
