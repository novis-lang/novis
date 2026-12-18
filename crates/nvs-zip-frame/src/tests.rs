//! Each record's fields at their APPNOTE offsets, and every entry read back through the central
//! directory, as a reader that trusts only the directory reads it.

use miniz_oxide::inflate::decompress_to_vec;

use super::*;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn us(value: impl TryInto<usize>) -> usize {
    value.try_into().ok().unwrap()
}

/// An entry as the central directory gives it, with its zip64 values applied.
#[derive(Debug)]
struct Listed {
    name: String,
    method: u16,
    needed: u16,
    crc: u32,
    packed: u64,
    raw: u64,
    offset: u64,
    /// The zip64 extra's fields, in order, when there is one.
    wide: Vec<u64>,
    unix: Option<u32>,
}

/// The entries and the count, read from the end record or the zip64 end record.
fn directory(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let end = bytes.len() - 22;
    assert_eq!(u32_at(bytes, end), END);
    let mut count = u64::from(u16_at(bytes, end + 10));
    let mut start = u64::from(u32_at(bytes, end + 16));
    if count == 0xFFFF || start == 0xFFFF_FFFF {
        let locator = end - 20;
        assert_eq!(u32_at(bytes, locator), LOCATOR64);
        let end64 = us(u64_at(bytes, locator + 8));
        assert_eq!(u32_at(bytes, end64), END64);
        assert_eq!(u64_at(bytes, end64 + 4), 44);
        assert_eq!(u16_at(bytes, end64 + 14), VERSION64);
        count = u64_at(bytes, end64 + 32);
        start = u64_at(bytes, end64 + 48);
    }
    let mut at = us(start);
    let mut listed = Vec::new();
    for _ in 0..count {
        assert_eq!(u32_at(bytes, at), CENTRAL);
        let name_len = us(u16_at(bytes, at + 28));
        let extra_len = us(u16_at(bytes, at + 30));
        let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).unwrap();
        let mut entry = Listed {
            name,
            method: u16_at(bytes, at + 10),
            needed: u16_at(bytes, at + 6),
            crc: u32_at(bytes, at + 16),
            packed: u64::from(u32_at(bytes, at + 20)),
            raw: u64::from(u32_at(bytes, at + 24)),
            offset: u64::from(u32_at(bytes, at + 42)),
            wide: Vec::new(),
            unix: None,
        };
        let mut extra = at + 46 + name_len;
        let extra_end = extra + extra_len;
        while extra < extra_end {
            let id = u16_at(bytes, extra);
            let len = us(u16_at(bytes, extra + 2));
            let body = extra + 4;
            if id == EXTRA_ZIP64 {
                let mut field = body;
                for value in [&mut entry.raw, &mut entry.packed, &mut entry.offset] {
                    if *value == 0xFFFF_FFFF {
                        *value = u64_at(bytes, field);
                        entry.wide.push(*value);
                        field += 8;
                    }
                }
                assert_eq!(field, body + len);
            } else if id == EXTRA_TIME {
                assert_eq!(len, 5);
                assert_eq!(bytes[body], 1);
                entry.unix = Some(u32_at(bytes, body + 1));
            }
            extra = body + len;
        }
        listed.push(entry);
        at = extra_end;
    }
    (listed, count)
}

/// The data of `entry`, inflated, checked against its CRC-32.
fn data(bytes: &[u8], entry: &Listed) -> Vec<u8> {
    let at = us(entry.offset);
    assert_eq!(u32_at(bytes, at), LOCAL);
    let start = at + 30 + us(u16_at(bytes, at + 26)) + us(u16_at(bytes, at + 28));
    let packed = &bytes[start..start + us(entry.packed)];
    let raw = if entry.method == 0 {
        packed.to_vec()
    } else {
        decompress_to_vec(packed).unwrap()
    };
    assert_eq!(raw.len() as u64, entry.raw);
    assert_eq!(crc32fast::hash(&raw), entry.crc);
    raw
}

fn written(options: Options, write: impl FnOnce(&mut Archive)) -> Vec<u8> {
    let mut archive = Archive::new(options);
    write(&mut archive);
    archive.close().unwrap();
    archive.take()
}

fn text(times: usize) -> Vec<u8> {
    b"<row>an invoice line that repeats</row>".repeat(times)
}

#[test]
fn a_deflated_entry_has_its_fields_at_their_appnote_offsets() {
    let bytes = written(Options::reproducible(), |archive| {
        archive.begin("a.xml", DEFAULT_LEVEL, None).unwrap();
        archive.write(b"<a>hello</a>").unwrap();
        archive.write(b"<a>hello</a>").unwrap();
    });
    // The local header: bit 3 and bit 11, method 8, 1980-01-01, and no CRC-32 or sizes.
    assert_eq!(u32_at(&bytes, 0), LOCAL);
    assert_eq!(u16_at(&bytes, 4), 20);
    assert_eq!(u16_at(&bytes, 6), (1 << 3) | (1 << 11));
    assert_eq!(u16_at(&bytes, 8), 8);
    assert_eq!(u16_at(&bytes, 10), 0);
    assert_eq!(u16_at(&bytes, 12), (1 << 5) | 1);
    assert_eq!(
        [u32_at(&bytes, 14), u32_at(&bytes, 18), u32_at(&bytes, 22)],
        [0; 3]
    );
    assert_eq!(u16_at(&bytes, 26), 5);
    assert_eq!(u16_at(&bytes, 28), 0);
    assert_eq!(&bytes[30..35], b"a.xml");

    let (listed, count) = directory(&bytes);
    assert_eq!(count, 1);
    let entry = &listed[0];
    assert_eq!(data(&bytes, entry), b"<a>hello</a><a>hello</a>");
    // The data descriptor follows the data.
    let descriptor = 35 + us(entry.packed);
    assert_eq!(u32_at(&bytes, descriptor), DESCRIPTOR);
    assert_eq!(u32_at(&bytes, descriptor + 4), entry.crc);
    assert_eq!(u64::from(u32_at(&bytes, descriptor + 8)), entry.packed);
    assert_eq!(u64::from(u32_at(&bytes, descriptor + 12)), entry.raw);

    // The central row: made by and needs 2.0, no attributes, offset 0.
    let row = descriptor + 16;
    assert_eq!(u32_at(&bytes, row), CENTRAL);
    assert_eq!(u16_at(&bytes, row + 4), 20);
    assert_eq!(u16_at(&bytes, row + 6), 20);
    assert_eq!(u16_at(&bytes, row + 8), (1 << 3) | (1 << 11));
    assert_eq!(u32_at(&bytes, row + 38), 0);
    assert_eq!(u32_at(&bytes, row + 42), 0);

    // The end record: one entry, the directory's size and offset, no comment.
    let end = bytes.len() - 22;
    assert_eq!(u16_at(&bytes, end + 8), 1);
    assert_eq!(u16_at(&bytes, end + 10), 1);
    assert_eq!(us(u32_at(&bytes, end + 12)), end - row);
    assert_eq!(us(u32_at(&bytes, end + 16)), row);
    assert_eq!(u16_at(&bytes, end + 20), 0);
}

#[test]
fn a_stored_entry_has_its_crc_and_sizes_in_the_local_header() {
    let bytes = written(Options::reproducible(), |archive| {
        archive.stored("mimetype", b"application/epub+zip").unwrap();
        archive.begin("b.txt", 1, None).unwrap();
        archive.write(b"after").unwrap();
    });
    assert_eq!(u16_at(&bytes, 6), 1 << 11);
    assert_eq!(u16_at(&bytes, 8), 0);
    assert_eq!(u32_at(&bytes, 14), crc32fast::hash(b"application/epub+zip"));
    assert_eq!([u32_at(&bytes, 18), u32_at(&bytes, 22)], [20, 20]);
    assert_eq!(&bytes[30..38], b"mimetype");
    assert_eq!(&bytes[38..58], b"application/epub+zip");
    // The next local header follows the data at once: there is no descriptor.
    assert_eq!(u32_at(&bytes, 58), LOCAL);
    let (listed, _) = directory(&bytes);
    assert_eq!(listed[0].method, 0);
    assert_eq!(data(&bytes, &listed[0]), b"application/epub+zip");
    assert_eq!(data(&bytes, &listed[1]), b"after");
}

#[test]
fn levels_1_and_9_deflate_and_level_0_writes_stored_deflate_blocks() {
    let input = text(4000);
    let bytes = written(Options::reproducible(), |archive| {
        for (name, level) in [("one.xml", 1), ("nine.xml", 9), ("zero.xml", 0)] {
            archive.begin(name, level, None).unwrap();
            for chunk in input.chunks(7000) {
                archive.write(chunk).unwrap();
            }
        }
    });
    let (listed, _) = directory(&bytes);
    for entry in &listed {
        assert_eq!(entry.method, 8);
        assert_eq!(data(&bytes, entry), input, "{}", entry.name);
    }
    let [one, nine, zero] = &listed[..] else {
        panic!("three entries")
    };
    assert!(nine.packed <= one.packed);
    assert!(one.packed < zero.raw / 10);
    // Level 0: every block is stored (BTYPE 00), so the data is the input and a 5-byte header per
    // block of at most 65,535 bytes.
    let at = us(zero.offset) + 30 + "zero.xml".len();
    assert_eq!(bytes[at] & 0b110, 0);
    let blocks = zero.raw.div_ceil(0xFFFF);
    assert!(zero.packed >= zero.raw + 5 * blocks, "{zero:?}");
    assert!(zero.packed <= worst_packed(zero.raw), "{zero:?}");
}

#[test]
fn a_level_above_9_is_an_error() {
    let mut archive = Archive::new(Options::reproducible());
    assert_eq!(archive.begin("a", 10, None), Err(Error::Level(10)));
}

/// Zip64 on, with limits small enough to pass.
fn small(entries: u64, field: u64, streamed: u64) -> Options {
    Options {
        time: Time::DOS_EPOCH,
        zip64: true,
        unix_mode: false,
        limits: Limits {
            entries,
            field,
            streamed,
        },
    }
}

#[test]
fn an_archive_under_every_limit_has_no_zip64_record() {
    let bytes = written(small(4, 1 << 20, 1 << 20), |archive| {
        for name in ["a", "b", "c"] {
            archive.begin(name, 6, None).unwrap();
            archive.write(b"x").unwrap();
        }
    });
    let end = bytes.len() - 22;
    assert_ne!(u32_at(&bytes, end - 20), LOCATOR64);
    let (listed, count) = directory(&bytes);
    assert_eq!(count, 3);
    assert!(
        listed
            .iter()
            .all(|entry| entry.wide.is_empty() && entry.needed == 20)
    );
}

#[test]
fn past_the_entry_count_the_zip64_end_record_carries_the_count() {
    let bytes = written(small(3, 1 << 20, 1 << 20), |archive| {
        for name in ["a", "b", "c", "d"] {
            archive.begin(name, 6, None).unwrap();
            archive.write(name.as_bytes()).unwrap();
        }
    });
    let end = bytes.len() - 22;
    assert_eq!(u16_at(&bytes, end + 8), 0xFFFF);
    assert_eq!(u16_at(&bytes, end + 10), 0xFFFF);
    let (listed, count) = directory(&bytes);
    assert_eq!(count, 4);
    for entry in &listed {
        assert_eq!(data(&bytes, entry), entry.name.as_bytes());
    }
}

#[test]
fn past_the_field_an_offset_is_in_the_zip64_extra() {
    let bytes = written(small(0xFFFF, 200, 1 << 20), |archive| {
        for name in ["a", "b", "c"] {
            archive.begin(name, 0, None).unwrap();
            archive.write(&[b'n'; 90]).unwrap();
        }
    });
    let (listed, _) = directory(&bytes);
    assert!(listed[0].wide.is_empty());
    let last = &listed[2];
    assert!(last.offset >= 200);
    assert_eq!(last.wide, [last.offset]);
    assert_eq!(last.needed, VERSION64);
    assert_eq!(data(&bytes, last), [b'n'; 90]);
    // The directory starts past the field too, so the end record points at the zip64 one.
    let end = bytes.len() - 22;
    assert_eq!(u32_at(&bytes, end + 16), 0xFFFF_FFFF);
    assert_eq!(u32_at(&bytes, end - 20), LOCATOR64);
}

#[test]
fn an_entry_of_known_size_past_the_limit_has_a_local_zip64_extra_and_a_wide_descriptor() {
    let input = vec![b'z'; 3000];
    let bytes = written(small(0xFFFF, 1000, 900), |archive| {
        archive.begin("big", 0, Some(3000)).unwrap();
        archive.write(&input).unwrap();
    });
    // The local header: version 4.5, both sizes 0xFFFFFFFF, and a 20-byte zip64 extra.
    assert_eq!(u16_at(&bytes, 4), VERSION64);
    assert_eq!([u32_at(&bytes, 18), u32_at(&bytes, 22)], [u32::MAX; 2]);
    assert_eq!(u16_at(&bytes, 28), 20);
    assert_eq!(u16_at(&bytes, 33), EXTRA_ZIP64);
    assert_eq!(u16_at(&bytes, 35), 16);
    let (listed, _) = directory(&bytes);
    let entry = &listed[0];
    assert_eq!(entry.wide, [3000, entry.packed]);
    assert_eq!(data(&bytes, entry), input);
    // The descriptor's sizes are 8 bytes each.
    let descriptor = 33 + 20 + us(entry.packed);
    assert_eq!(u32_at(&bytes, descriptor), DESCRIPTOR);
    assert_eq!(u64_at(&bytes, descriptor + 8), entry.packed);
    assert_eq!(u64_at(&bytes, descriptor + 16), 3000);
    assert_eq!(u32_at(&bytes, descriptor + 24), CENTRAL);
}

#[test]
fn an_entry_of_unknown_size_stops_at_the_streamed_limit() {
    let mut archive = Archive::new(small(0xFFFF, 1000, 900));
    archive.begin("chunks", 0, None).unwrap();
    archive.write(&[b'z'; 800]).unwrap();
    assert_eq!(archive.write(&[b'z'; 200]), Err(Error::EntryTooLarge));
}

#[test]
fn with_zip64_off_a_value_past_a_limit_stops_the_archive() {
    let mut options = small(2, 1000, 900);
    options.zip64 = false;
    let mut archive = Archive::new(options);
    archive.stored("a", b"a").unwrap();
    archive.stored("b", b"b").unwrap();
    assert_eq!(archive.stored("c", b"c"), Err(Error::TooManyEntries));

    let mut archive = Archive::new(options);
    archive.begin("big", 0, Some(3000)).unwrap();
    assert_eq!(archive.write(&[0; 3000]), Err(Error::ArchiveTooLarge));
}

#[test]
fn a_time_is_written_in_dos_fields_and_an_extended_timestamp() {
    // 2024-02-29 13:45:31 UTC.
    let time = Time::from_unix(1_709_214_331);
    assert_eq!(time.date, ((2024 - 1980) << 9) | (2 << 5) | 29);
    assert_eq!(time.time, (13 << 11) | (45 << 5) | 15);
    assert_eq!(time.unix, Some(1_709_214_331));
    assert_eq!(Time::from_unix(0).date, Time::DOS_EPOCH.date);
    assert_eq!(Time::from_unix(-1).unix, None);

    let options = Options {
        time,
        zip64: true,
        unix_mode: true,
        limits: Limits::ZIP,
    };
    let bytes = written(options, |archive| {
        archive.stored("a.txt", b"a").unwrap();
    });
    assert_eq!(u16_at(&bytes, 10), time.time);
    assert_eq!(u16_at(&bytes, 12), time.date);
    assert_eq!(u16_at(&bytes, 28), 9);
    assert_eq!(u16_at(&bytes, 35), EXTRA_TIME);
    let (listed, _) = directory(&bytes);
    assert_eq!(listed[0].unix, Some(1_709_214_331));
    let row = 30 + 5 + 9 + 1;
    assert_eq!(u16_at(&bytes, row + 4), UNIX_HOST | 20);
    assert_eq!(u32_at(&bytes, row + 38), UNIX_FILE);
}
