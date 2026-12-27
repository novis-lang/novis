//! How a zip archive is framed when it is written forward and never sought back into
//! (`rule:core-classes/zip-is-written-as-a-stream`). `Core\Zip\Writer` in `nvs-stdlib` and the
//! spreadsheet component's xlsx and ods writers both frame their archives here, so there is one
//! writer of zip records in the tree.
//!
//! [`Archive`] frames each entry the way a stream must. [`Archive::begin`] writes a local header
//! with general-purpose bit 3 set, so its CRC-32 and sizes are zero there. [`Archive::write`]
//! deflates the data as it comes (method 8), at the entry's own level from 0 to 9. Level 0 writes
//! stored deflate blocks, which cost 5 bytes per block and which every reader takes, where a
//! stored entry with a data descriptor cannot be delimited by a forward-only reader.
//! [`Archive::end`] writes the data descriptor with the real CRC-32 and sizes.
//! [`Archive::stored`] writes a whole entry at once, uncompressed (method 0), with its CRC-32 and
//! sizes in the local header and no descriptor, which an EPUB's or an ods's `mimetype` needs.
//! [`Archive::close`] writes the central directory and the end record. Every name is UTF-8
//! (bit 11).
//!
//! **What an archive carries is its [`Options`].** One [`Time`] serves every entry: the DOS
//! date and time in UTC, and, when it has one, the Unix time in an extended-timestamp extra field
//! (0x5455). [`Options::reproducible`] is 1980-01-01 00:00 with no extra field, zip64 off and no
//! file mode, which is the spreadsheet's archive byte for byte, so two archives of equal content
//! are equal bytes (`rule:core-classes/spreadsheet-output-is-inert`).
//!
//! **Zip64 is written only where a field does not fit.** A size or an offset at or past
//! [`Limits::field`] is written as `0xFFFFFFFF` with its value in a zip64 extra field of the
//! central directory, and a count at or past [`Limits::entries`], or a directory offset or size
//! past the field, adds the zip64 end record and its locator. An archive under every limit has no
//! zip64 record at all, so every old reader opens it. An entry whose size is known before it is
//! written and whose deflated size could reach [`Limits::streamed`] gets a local zip64 extra
//! field and an 8-byte data descriptor (APPNOTE 4.3.9.2). An entry of unknown size has 32-bit
//! descriptor fields, so it stops with [`Error::EntryTooLarge`] when its input or its output
//! reaches [`Limits::streamed`]. With zip64 off, a value past a limit is [`Error::ArchiveTooLarge`]
//! or [`Error::TooManyEntries`] at the call that would write it, and a reader never gets a file
//! whose sizes wrap.
//!
//! **The limits are a value, so a test reaches them without writing 4 GiB.** [`Limits::ZIP`] is
//! the format's own, and a test passes smaller ones. A smaller limit only writes the zip64
//! records sooner, and those records are valid at any size.
//!
//! **What it keeps.** The bytes produced wait in [`Archive::take`]'s buffer until the caller
//! takes them, so the archive keeps no byte it has already given out. One [`CompressorOxide`]
//! serves every entry and is reset between them, allocated when the archive is made. Each entry
//! keeps its name and a row of about 60 bytes for the central directory until
//! [`Archive::close`]. Nothing grows with the size of an entry's data.

use std::fmt;

use miniz_oxide::DataFormat;
use miniz_oxide::deflate::core::{
    CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output, create_comp_flags_from_zip_params,
};

/// The local header's signature.
const LOCAL: u32 = 0x0403_4b50;
/// The data descriptor's signature.
const DESCRIPTOR: u32 = 0x0807_4b50;
/// A central directory row's signature.
const CENTRAL: u32 = 0x0201_4b50;
/// The end of central directory record's signature.
const END: u32 = 0x0605_4b50;
/// The zip64 end of central directory record's signature.
const END64: u32 = 0x0606_4b50;
/// The zip64 end locator's signature.
const LOCATOR64: u32 = 0x0706_4b50;

/// The zip64 extended information extra field's id.
const EXTRA_ZIP64: u16 = 0x0001;
/// The extended timestamp extra field's id.
const EXTRA_TIME: u16 = 0x5455;

/// Version 2.0, the first with deflate.
const VERSION: u16 = 20;
/// Version 4.5, the first with zip64.
const VERSION64: u16 = 45;
/// Bit 3, sizes in a data descriptor.
const DESCRIPTOR_FLAG: u16 = 1 << 3;
/// Bit 11, a UTF-8 name.
const UTF8_FLAG: u16 = 1 << 11;
/// A file with mode `0644`, in the high half of the external attributes.
const UNIX_FILE: u32 = 0o100_644 << 16;
/// Unix, in the high byte of "version made by".
const UNIX_HOST: u16 = 3 << 8;

/// The deflate level the spreadsheet writes at: zlib's default.
pub const DEFAULT_LEVEL: u8 = 6;
/// The highest deflate level.
pub const MAX_LEVEL: u8 = 9;

/// What stops an archive. Every error leaves the archive unusable: the caller discards it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A name of 65,536 bytes or more.
    NameTooLong,
    /// A level above [`MAX_LEVEL`].
    Level(u8),
    /// One more entry than [`Limits::entries`] allows, with zip64 off.
    TooManyEntries,
    /// An offset, a size or the directory past [`Limits::field`], with zip64 off.
    ArchiveTooLarge,
    /// An entry of unknown size whose input or output reached [`Limits::streamed`].
    EntryTooLarge,
    /// [`Archive::write`] with no entry open.
    NoEntry,
    /// The compressor stopped with a status other than the expected one.
    Compressor(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameTooLong => f.write_str("an entry name is longer than 65,535 bytes"),
            Self::Level(level) => write!(f, "the level {level} is not from 0 to {MAX_LEVEL}"),
            Self::TooManyEntries => f.write_str("the archive has more than 65,535 entries"),
            Self::ArchiveTooLarge => f.write_str("the archive is larger than 4 GB"),
            Self::EntryTooLarge => f.write_str("an entry of unknown size is larger than 4 GB"),
            Self::NoEntry => f.write_str("no zip entry is open"),
            Self::Compressor(status) => write!(f, "the compressor stopped with {status}"),
        }
    }
}

impl std::error::Error for Error {}

/// The values at which a classic zip field stops fitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A count of entries at or past this needs the zip64 end record.
    pub entries: u64,
    /// A size or an offset at or past this needs a zip64 field.
    pub field: u64,
    /// An entry of unknown size stops when its input or output reaches this, and an entry of
    /// known size gets a local zip64 extra when its deflated size could reach it.
    pub streamed: u64,
}

impl Limits {
    /// The format's own limits: 65,535 entries, 32-bit fields, and an entry of unknown size up to
    /// 64 KiB short of 4 GiB.
    pub const ZIP: Self = Self {
        entries: 0xFFFF,
        field: 0xFFFF_FFFF,
        streamed: 0xFFFF_0000,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::ZIP
    }
}

/// The one time every entry of an archive carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Time {
    /// The DOS date: years since 1980, month and day.
    pub date: u16,
    /// The DOS time: hours, minutes and seconds halved.
    pub time: u16,
    /// The Unix time, written in an extended-timestamp extra field when present.
    pub unix: Option<u32>,
}

impl Time {
    /// 1980-01-01 00:00, the earliest DOS time, with no extended timestamp.
    pub const DOS_EPOCH: Self = Self {
        date: (1 << 5) | 1,
        time: 0,
        unix: None,
    };

    /// The time `seconds` after 1970-01-01 00:00 UTC. The DOS fields are clamped to the range
    /// they can show, 1980 to 2107, and the extended timestamp is present when `seconds` fits 32
    /// unsigned bits.
    pub fn from_unix(seconds: i64) -> Self {
        let unix = u32::try_from(seconds).ok();
        // 1980-01-01 and 2107-12-31 23:59:58.
        let seconds = seconds.clamp(315_532_800, 4_354_819_198);
        let days = seconds.div_euclid(86_400);
        let of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil(days);
        let date = ((year - 1980) << 9) | (month << 5) | day;
        let time = ((of_day / 3600) << 11) | ((of_day % 3600 / 60) << 5) | (of_day % 60 / 2);
        Self {
            date: u16::try_from(date).unwrap_or(u16::MAX),
            time: u16::try_from(time).unwrap_or(u16::MAX),
            unix,
        }
    }
}

/// The proleptic Gregorian year, month and day of `days` after 1970-01-01.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// What every entry of an archive shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The time every entry carries.
    pub time: Time,
    /// Whether a value past a limit is written with zip64, or stops the archive.
    pub zip64: bool,
    /// Whether every entry is recorded as made on Unix with mode `0644`.
    pub unix_mode: bool,
    /// Where the classic fields stop fitting.
    pub limits: Limits,
}

impl Options {
    /// 1980-01-01 00:00, no zip64 and no file mode: two archives of equal content are equal bytes.
    pub const fn reproducible() -> Self {
        Self {
            time: Time::DOS_EPOCH,
            zip64: false,
            unix_mode: false,
            limits: Limits::ZIP,
        }
    }
}

/// An entry's row in the central directory.
#[derive(Debug)]
struct Row {
    name: String,
    crc: u32,
    packed: u64,
    raw: u64,
    offset: u64,
    /// Method 0, sizes in the local header, or method 8 with a descriptor.
    stored: bool,
}

/// The entry being written.
#[derive(Debug)]
struct Open {
    name: String,
    offset: u64,
    crc: crc32fast::Hasher,
    raw: u64,
    packed: u64,
    /// The local header has a zip64 extra, so the descriptor's sizes are 8 bytes.
    wide: bool,
}

/// A zip archive being written as a stream.
pub struct Archive {
    out: Vec<u8>,
    written: u64,
    rows: Vec<Row>,
    open: Option<Open>,
    deflate: Box<CompressorOxide>,
    options: Options,
}

impl fmt::Debug for Archive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Archive")
            .field("size", &self.size())
            .field("entries", &self.rows.len())
            .field("open", &self.open.as_ref().map(|open| &open.name))
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

/// `value` in a 32-bit field: itself, or `0xFFFFFFFF` when it is at or past `limit`.
fn field32(value: u64, limit: u64) -> u32 {
    if value >= limit {
        u32::MAX
    } else {
        u32::try_from(value).unwrap_or(u32::MAX)
    }
}

/// The most bytes `raw` bytes can deflate to: stored blocks of at least 4 KiB at 5 bytes each,
/// and the final block.
fn worst_packed(raw: u64) -> u64 {
    raw.saturating_add(5 * (raw / 4096 + 1) + 16)
}

impl Archive {
    /// An empty archive that writes with `options`.
    pub fn new(options: Options) -> Self {
        Self {
            out: Vec::new(),
            written: 0,
            rows: Vec::new(),
            open: None,
            deflate: Box::new(CompressorOxide::new(create_comp_flags_from_zip_params(
                i32::from(DEFAULT_LEVEL),
                -15,
                0,
            ))),
            options,
        }
    }

    /// Every byte the archive has produced, taken or not.
    pub fn size(&self) -> u64 {
        self.written + self.out.len() as u64
    }

    /// The memory an entry's row takes, without its name.
    pub const ROW_BYTES: usize = size_of::<Row>();

    /// The size of the block the output buffer moves into when it gets `more` bytes, and `0` where
    /// they fit the block it has.
    pub fn growth(&self, more: usize) -> usize {
        let needed = self.out.len().saturating_add(more);
        if needed <= self.out.capacity() {
            0
        } else {
            needed.max(self.out.capacity().saturating_mul(2))
        }
    }

    /// The most bytes [`Self::close`] adds to the output buffer for the central directory and the
    /// records at its end. The last deflated bytes of an open entry come on top.
    pub fn directory_bytes(&self) -> usize {
        // The fixed part of a row and both extra fields, 46, 28 and 9 bytes.
        const ROW: usize = 83;
        // The two zip64 records, the end record and a descriptor, 56, 20, 22 and 24 bytes.
        const END: usize = 122;
        let open = self.open.as_ref().map(|open| open.name.len() + ROW);
        self.rows
            .iter()
            .map(|row| row.name.len() + ROW)
            .chain(open)
            .fold(END, usize::saturating_add)
    }

    /// The bytes produced since the last call, which the archive no longer keeps.
    pub fn take(&mut self) -> Vec<u8> {
        self.written += self.out.len() as u64;
        std::mem::take(&mut self.out)
    }

    /// Hands the bytes produced since the last call to `sink`, and then forgets them. The buffer
    /// keeps its capacity, so a writer that flushes after every chunk allocates it once, where
    /// [`Archive::take`] gives the buffer away and the next chunk allocates a new one.
    ///
    /// # Errors
    ///
    /// `sink`'s error, and then the bytes stay in the buffer.
    pub fn flush_to<E>(&mut self, sink: impl FnOnce(&[u8]) -> Result<(), E>) -> Result<(), E> {
        sink(&self.out)?;
        self.written += self.out.len() as u64;
        self.out.clear();
        Ok(())
    }

    /// The number of entries written or open.
    pub fn entries(&self) -> usize {
        self.rows.len() + usize::from(self.open.is_some())
    }

    /// Checks that one more entry named `name` fits, and returns its offset and its name's
    /// length.
    fn room(&self, name: &str) -> Result<(u64, u16), Error> {
        let limits = self.options.limits;
        let name_len = u16::try_from(name.len()).map_err(|_| Error::NameTooLong)?;
        let offset = self.size();
        if !self.options.zip64 {
            if self.rows.len() as u64 >= limits.entries {
                return Err(Error::TooManyEntries);
            }
            if offset >= limits.field {
                return Err(Error::ArchiveTooLarge);
            }
        }
        Ok((offset, name_len))
    }

    /// The bytes of the extended timestamp, or nothing.
    fn time_extra(&self, out: &mut Vec<u8>) {
        if let Some(unix) = self.options.time.unix {
            put16(out, EXTRA_TIME);
            put16(out, 5);
            out.push(1);
            put32(out, unix);
        }
    }

    /// The length of [`Self::time_extra`]'s bytes.
    fn time_extra_len(&self) -> u16 {
        if self.options.time.unix.is_some() {
            9
        } else {
            0
        }
    }

    /// Writes a local header. `sizes` is the CRC-32 and the two sizes of an entry written whole,
    /// and `wide` adds a zip64 extra field.
    fn local(
        &mut self,
        name: &str,
        name_len: u16,
        stored: bool,
        sizes: Option<(u32, u64)>,
        wide: bool,
    ) {
        let flags = if stored {
            UTF8_FLAG
        } else {
            UTF8_FLAG | DESCRIPTOR_FLAG
        };
        let extra_len = self.time_extra_len() + if wide { 20 } else { 0 };
        let time = self.options.time;
        let mut out = std::mem::take(&mut self.out);
        put32(&mut out, LOCAL);
        put16(&mut out, if wide { VERSION64 } else { VERSION });
        put16(&mut out, flags);
        put16(&mut out, if stored { 0 } else { 8 });
        put16(&mut out, time.time);
        put16(&mut out, time.date);
        let (crc, size) = sizes.unwrap_or((0, 0));
        put32(&mut out, crc);
        if wide {
            put32(&mut out, u32::MAX);
            put32(&mut out, u32::MAX);
        } else {
            let size = u32::try_from(size).unwrap_or(u32::MAX);
            put32(&mut out, size);
            put32(&mut out, size);
        }
        put16(&mut out, name_len);
        put16(&mut out, extra_len);
        out.extend_from_slice(name.as_bytes());
        if wide {
            put16(&mut out, EXTRA_ZIP64);
            put16(&mut out, 16);
            put64(&mut out, size);
            put64(&mut out, size);
        }
        self.time_extra(&mut out);
        self.out = out;
    }

    /// Writes the whole entry `name` uncompressed (method 0), with its CRC-32 and sizes in its
    /// local header, ending the open entry first.
    pub fn stored(&mut self, name: &str, data: &[u8]) -> Result<(), Error> {
        self.stored_head(name, data)?;
        self.out.extend_from_slice(data);
        Ok(())
    }

    /// [`Self::stored`] without the bytes of `data`, for a caller that writes them itself. The
    /// caller takes the output, writes `data` after it, and then calls [`Self::passed`] with the
    /// length, before it calls anything else.
    pub fn stored_head(&mut self, name: &str, data: &[u8]) -> Result<(), Error> {
        self.end()?;
        let (offset, name_len) = self.room(name)?;
        let size = data.len() as u64;
        let wide = size >= self.options.limits.field;
        if wide && !self.options.zip64 {
            return Err(Error::ArchiveTooLarge);
        }
        let crc = crc32fast::hash(data);
        self.local(name, name_len, true, Some((crc, size)), wide);
        self.rows.push(Row {
            name: name.to_owned(),
            crc,
            packed: size,
            raw: size,
            offset,
            stored: true,
        });
        Ok(())
    }

    /// Counts `bytes` that the caller wrote itself after [`Self::stored_head`].
    pub fn passed(&mut self, bytes: usize) {
        self.written += bytes as u64;
    }

    /// Starts the entry `name`, deflated at `level` from 0 to 9, ending the open entry first.
    /// `size` is the entry's input size when it is known before the data is written, which lets
    /// an entry past [`Limits::streamed`] be written with zip64.
    pub fn begin(&mut self, name: &str, level: u8, size: Option<u64>) -> Result<(), Error> {
        if level > MAX_LEVEL {
            return Err(Error::Level(level));
        }
        self.end()?;
        let (offset, name_len) = self.room(name)?;
        let wide = self.options.zip64
            && size.is_some_and(|size| worst_packed(size) >= self.options.limits.streamed);
        self.local(name, name_len, false, None, wide);
        self.deflate.reset();
        self.deflate.set_format_and_level(DataFormat::Raw, level);
        self.open = Some(Open {
            name: name.to_owned(),
            offset,
            crc: crc32fast::Hasher::new(),
            raw: 0,
            packed: 0,
            wide,
        });
        Ok(())
    }

    /// Deflates `data` into the open entry. The compressor may keep the tail of it until more
    /// comes or the entry ends.
    pub fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.compress(data, TDEFLFlush::None)
    }

    fn compress(&mut self, data: &[u8], flush: TDEFLFlush) -> Result<(), Error> {
        let Some(open) = self.open.as_mut() else {
            return Err(Error::NoEntry);
        };
        open.crc.update(data);
        open.raw += data.len() as u64;
        let before = self.out.len();
        let out = &mut self.out;
        let (status, consumed) = compress_to_output(&mut self.deflate, data, flush, |chunk| {
            out.extend_from_slice(chunk);
            true
        });
        let ok = match flush {
            TDEFLFlush::Finish => status == TDEFLStatus::Done,
            _ => status == TDEFLStatus::Okay,
        };
        if !ok || consumed != data.len() {
            return Err(Error::Compressor(format!("{status:?}")));
        }
        open.packed += (self.out.len() - before) as u64;
        let streamed = self.options.limits.streamed;
        if !open.wide && (open.raw >= streamed || open.packed >= streamed) {
            return Err(if self.options.zip64 {
                Error::EntryTooLarge
            } else {
                Error::ArchiveTooLarge
            });
        }
        Ok(())
    }

    /// Ends the open entry, if there is one, with its data descriptor.
    pub fn end(&mut self) -> Result<(), Error> {
        if self.open.is_none() {
            return Ok(());
        }
        self.compress(&[], TDEFLFlush::Finish)?;
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        let row = Row {
            name: open.name,
            crc: open.crc.finalize(),
            packed: open.packed,
            raw: open.raw,
            offset: open.offset,
            stored: false,
        };
        let out = &mut self.out;
        put32(out, DESCRIPTOR);
        put32(out, row.crc);
        if open.wide {
            put64(out, row.packed);
            put64(out, row.raw);
        } else {
            // `compress` stopped an entry that reached `streamed`, which is below 4 GiB.
            put32(out, u32::try_from(row.packed).unwrap_or(u32::MAX));
            put32(out, u32::try_from(row.raw).unwrap_or(u32::MAX));
        }
        self.rows.push(row);
        Ok(())
    }

    /// Ends the open entry and writes the central directory and the end record.
    pub fn close(&mut self) -> Result<(), Error> {
        self.out.reserve(self.directory_bytes());
        self.end()?;
        let Options {
            time,
            zip64,
            unix_mode,
            limits,
        } = self.options;
        let start = self.size();
        let before = self.out.len();
        let mut out = std::mem::take(&mut self.out);
        for row in &self.rows {
            let raw = field32(row.raw, limits.field);
            let packed = field32(row.packed, limits.field);
            let offset = field32(row.offset, limits.field);
            let wide = [raw, packed, offset].contains(&u32::MAX);
            if wide && !zip64 {
                self.out = out;
                return Err(Error::ArchiveTooLarge);
            }
            let wide_len: u16 = [raw, packed, offset]
                .iter()
                .filter(|&&field| field == u32::MAX)
                .map(|_| 8)
                .sum();
            let needed = if wide { VERSION64 } else { VERSION };
            put32(&mut out, CENTRAL);
            put16(
                &mut out,
                if unix_mode {
                    UNIX_HOST | needed
                } else {
                    needed
                },
            );
            put16(&mut out, needed);
            if row.stored {
                put16(&mut out, UTF8_FLAG);
                put16(&mut out, 0);
            } else {
                put16(&mut out, UTF8_FLAG | DESCRIPTOR_FLAG);
                put16(&mut out, 8);
            }
            put16(&mut out, time.time);
            put16(&mut out, time.date);
            put32(&mut out, row.crc);
            put32(&mut out, packed);
            put32(&mut out, raw);
            // `room` refused a name of 65,536 bytes or more.
            put16(&mut out, u16::try_from(row.name.len()).unwrap_or(u16::MAX));
            let extra_len = self.time_extra_len() + if wide { 4 + wide_len } else { 0 };
            put16(&mut out, extra_len);
            put16(&mut out, 0);
            put16(&mut out, 0);
            put16(&mut out, 0);
            put32(&mut out, if unix_mode { UNIX_FILE } else { 0 });
            put32(&mut out, offset);
            out.extend_from_slice(row.name.as_bytes());
            if wide {
                put16(&mut out, EXTRA_ZIP64);
                put16(&mut out, wide_len);
                if raw == u32::MAX {
                    put64(&mut out, row.raw);
                }
                if packed == u32::MAX {
                    put64(&mut out, row.packed);
                }
                if offset == u32::MAX {
                    put64(&mut out, row.offset);
                }
            }
            self.time_extra(&mut out);
        }
        let directory = (out.len() - before) as u64;
        let count = self.rows.len() as u64;
        let wide = count >= limits.entries || directory >= limits.field || start >= limits.field;
        if wide && !zip64 {
            self.out = out;
            return Err(if count >= limits.entries {
                Error::TooManyEntries
            } else {
                Error::ArchiveTooLarge
            });
        }
        if wide {
            let end64 = self.written + out.len() as u64;
            put32(&mut out, END64);
            put64(&mut out, 44);
            put16(
                &mut out,
                if unix_mode {
                    UNIX_HOST | VERSION64
                } else {
                    VERSION64
                },
            );
            put16(&mut out, VERSION64);
            put32(&mut out, 0);
            put32(&mut out, 0);
            put64(&mut out, count);
            put64(&mut out, count);
            put64(&mut out, directory);
            put64(&mut out, start);
            put32(&mut out, LOCATOR64);
            put32(&mut out, 0);
            put64(&mut out, end64);
            put32(&mut out, 1);
        }
        let count16 = if count >= limits.entries {
            u16::MAX
        } else {
            u16::try_from(count).unwrap_or(u16::MAX)
        };
        put32(&mut out, END);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put16(&mut out, count16);
        put16(&mut out, count16);
        put32(&mut out, field32(directory, limits.field));
        put32(&mut out, field32(start, limits.field));
        put16(&mut out, 0);
        self.out = out;
        Ok(())
    }
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests;
