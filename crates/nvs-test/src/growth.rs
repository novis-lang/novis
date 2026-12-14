//! How a growth test judges the live heap at rest
//! (`rule:programs/memory-comes-back-to-its-baseline`).
//!
//! **A leak is growth with the run count, and a fixed offset is not one.** A reading at rest can
//! sit up to about 1.5 KB off another, from which thread built a record or which per-thread block
//! exists at that moment. That offset does not grow with the work done. So an operation kind runs
//! twice to warm up, the heap is read at rest after each run [`READ_AFTER`] names, and the kind
//! fails when its last reading is more than [`OFFSET`] bytes above its first ([`assert_flat`]).
//!
//! **200 runs between the first and the last reading keep a 16-byte leak visible.** One 16-byte
//! block per run adds 3200 bytes, and with the worst offset pulling the other way the last reading
//! is still 1664 bytes above the first. A case of one event, such as a server's first connection,
//! has no run count: it reads the heap before and after, and the same [`OFFSET`] judges the two.
//!
//! The suites that use it are `nvs-cli`'s `zero_growth` and `cold_memory`, and `nvs-lsp`'s
//! `lsp_zero_growth`. Each runs about 20 times the runs a comparison of two readings took.

/// The runs after which a growth case reads the heap at rest. The first two runs warm up.
pub const READ_AFTER: [usize; 5] = [2, 52, 102, 152, 202];

/// The run after which the last reading is taken: the number of runs of each kind.
pub const LAST_RUN: usize = READ_AFTER[READ_AFTER.len() - 1];

/// How many bytes the last reading may sit above the first. It is above every offset a reading
/// read on macOS, Linux and Windows (1526 at most), and below what a 16-byte leak per run adds
/// over [`READ_AFTER`]'s 200 runs once that offset is taken off.
pub const OFFSET: i64 = 1536;

/// Whether `readings` grew: its last is more than [`OFFSET`] above its first. A reading below
/// the first is not growth.
#[must_use]
pub fn grew(readings: &[i64]) -> bool {
    match (readings.first(), readings.last()) {
        (Some(first), Some(last)) => last - first > OFFSET,
        _ => false,
    }
}

/// Fails with every kind in `kinds` whose readings [`grew`], naming each of its readings, so a
/// trend is visible. A case runs every kind it covers before it calls this.
///
/// # Panics
///
/// When a kind grew.
pub fn assert_flat(kinds: &[(&str, Vec<i64>)]) {
    let named: Vec<String> = kinds
        .iter()
        .filter(|(_, readings)| grew(readings))
        .map(|(kind, readings)| {
            let first = readings.first().copied().unwrap_or_default();
            let last = readings.last().copied().unwrap_or_default();
            format!(
                "{kind}: {} bytes, readings {readings:?}",
                last - first
            )
        })
        .collect();
    assert!(
        named.is_empty(),
        "the last reading is more than {OFFSET} bytes above the first:\n{}",
        named.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_16_byte_leak_per_run_grows_past_the_worst_offset() {
        let runs = i64::try_from(LAST_RUN - READ_AFTER[0]).expect("a small count");
        let worst = 1526;
        assert!(grew(&[0, 16 * runs - worst]));
        assert!(!grew(&[0, worst]));
        assert!(!grew(&[0, -5000]));
    }
}
