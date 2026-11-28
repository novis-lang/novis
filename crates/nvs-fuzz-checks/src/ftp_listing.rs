use std::time::{Duration, SystemTime};

use nvs_stdlib::fuzz::{FTP_LISTING_LINE, FtpEntry, FtpKind, FtpListing};

/// 10000-01-01 in seconds since 1970: no listing time is this late.
const YEAR_10000: u64 = 253_402_300_800;

/// The FTP listing reader must not panic on any bytes, and every item it reads
/// is one a program can use.
///
/// The bytes are read as a listing with the clock at 2024-06-01. No line holds
/// a line break or is longer than [`FTP_LISTING_LINE`]. The `LIST` forms give
/// at most one item or one skip per line, and never `.` or `..`. Every item of
/// either form has a name that is not empty and holds no line break, a size
/// only when it is a file, and a time, where it has one, from 1970 to 9999. A
/// Unix permission word from an `ls -l` line has no bit past `0o7777`.
pub fn ftp_listing(data: &[u8]) {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_717_200_000);
    let Some(FtpListing {
        lines,
        items,
        skipped,
        facts,
    }) = nvs_stdlib::fuzz::ftp_listing(data, now)
    else {
        return;
    };
    for line in &lines {
        assert!(!line.contains(&b'\n'), "a line holds a line break");
        assert!(line.len() <= FTP_LISTING_LINE, "a line of {}", line.len());
    }
    assert!(items.len() + skipped <= lines.len());
    assert!(facts.len() <= lines.len());
    for item in &items {
        assert!(item.name != "." && item.name != "..", "{item:?}");
        assert!(
            item.permissions.is_none_or(|bits| bits <= 0o7777),
            "{item:?}"
        );
        usable(item);
    }
    for item in &facts {
        usable(item);
    }
}

/// `item` has a name, a size only as a file, and a time in range.
fn usable(item: &FtpEntry) {
    assert!(!item.name.is_empty(), "an item has no name");
    assert!(!item.name.contains('\n'), "{item:?}");
    assert!(
        item.size.is_none() || item.kind == FtpKind::File,
        "{item:?}"
    );
    if let Some(at) = item.modified {
        let seconds = at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|after| after.as_secs());
        assert!(
            seconds.is_ok_and(|seconds| seconds <= YEAR_10000),
            "{item:?}"
        );
    }
}
