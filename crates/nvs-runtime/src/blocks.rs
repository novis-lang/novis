//! A table of every live block, for finding the owner of a live-heap step at rest. Only a build
//! with the `blocks` feature has it, and no default build does.
//!
//! [`budget::process_live_bytes`](crate::budget::process_live_bytes) says *that* the live heap
//! moved between two rests. The balance of one thread cannot say *where* when the blocks cross
//! threads: a compile on one thread and frees on another move each balance by megabytes around a
//! step of 48 bytes. This table records each block [`Accounting`](crate::budget) allocates and
//! drops it when the block is freed, so two dumps at two rests, diffed by address, name every
//! block the second rest has and the first did not.
//!
//! A block whose size `NVS_BLOCKS_TRACE` names (sizes in bytes, comma-separated, at most
//! [`TRACED`]) also keeps the backtrace of its allocation. The variable is read at the first
//! [`dump`], so tracing starts after the first rest. A backtrace on every allocation is too slow
//! to run a probe, which is why only named sizes take one.
//!
//! The table's slots come from the platform heap ([`System`]), and the table never records a block
//! it allocates for itself, so the live heap it is read beside is the one a default build has.
//! A traced block's backtrace does count in the live heap, and so do its symbols once a dump
//! resolved them. With a size traced, the live heap moves by kilobytes at the rest after a new
//! traced block, so the diff of two dumps is the figure to read, and not the live heap.
//!
//! `bun nv serve-mem --blocks` builds with the feature, sends the reload endpoint's `blocks 1`
//! line at each rest and prints the difference between each two dumps.
//!
//! **What it spends:** 512 MiB of address space for the table, a global lock on every allocation,
//! free and resize, and one backtrace capture per traced allocation. That is why it is a feature.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// The table's slots, a power of two. A table more than three quarters full records no more
/// blocks and counts each one it missed. A compile of the 16-copy tree holds more than six
/// million blocks at its peak, so the table has room for 25 million.
const SLOTS: usize = 1 << 25;

/// The most sizes `NVS_BLOCKS_TRACE` may name.
pub const TRACED: usize = 8;

/// One live block: its address (0 for an empty slot), its size and the thread that allocated it.
#[derive(Clone, Copy)]
struct Slot {
    ptr: usize,
    size: u32,
    thread: u32,
}

/// The open-addressed table, with linear probing and backward-shift deletion, so a free leaves no
/// tombstone.
struct Table {
    slots: *mut Slot,
    len: usize,
    missed: usize,
}

#[expect(
    unsafe_code,
    reason = "the table's slots are only read and written under `TABLE`'s lock"
)]
// SAFETY: `slots` is owned by the table, allocated once and never freed, and every access to it
// holds the lock around the table.
unsafe impl Send for Table {}

static TABLE: Mutex<Table> = Mutex::new(Table {
    slots: std::ptr::null_mut(),
    len: 0,
    missed: 0,
});

/// The traced sizes, 0 for an unused entry.
static TRACE_SIZES: [AtomicUsize; TRACED] = [const { AtomicUsize::new(0) }; TRACED];

/// The backtrace of each live traced block, by address.
static TRACES: Mutex<Option<HashMap<usize, Backtrace>>> = Mutex::new(None);

/// The next thread number.
static NEXT_THREAD: AtomicU32 = AtomicU32::new(1);

thread_local! {
    /// Set while this thread records or dumps, so the table's own allocations are not recorded.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// This thread's number in the dump, 0 before its first record.
    static THREAD: Cell<u32> = const { Cell::new(0) };
}

/// Runs `body` unless this thread already records, with recording off for its own allocations.
fn guarded(body: impl FnOnce()) {
    if BUSY.with(Cell::get) {
        return;
    }
    BUSY.with(|busy| busy.set(true));
    body();
    BUSY.with(|busy| busy.set(false));
}

/// The slot a block's address starts its probe at.
fn home(ptr: usize) -> usize {
    ((ptr >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> (usize::BITS - SLOTS.trailing_zeros())
}

/// The table's slots, allocated on first use, or `None` where the platform heap has no room.
fn slots(table: &mut Table) -> Option<&mut [Slot]> {
    if table.slots.is_null() {
        let layout = Layout::array::<Slot>(SLOTS).ok()?;
        #[expect(
            unsafe_code,
            reason = "a layout of nonzero size, from the platform heap"
        )]
        // SAFETY: the layout's size is nonzero, and a zeroed `Slot` is an empty slot.
        let fresh = unsafe { System.alloc_zeroed(layout) };
        if fresh.is_null() {
            return None;
        }
        table.slots = fresh.cast();
    }
    #[expect(
        unsafe_code,
        reason = "the slots are SLOTS initialised `Slot`s the table owns"
    )]
    // SAFETY: `slots` points at `SLOTS` zeroed or written `Slot`s, allocated above and never
    // freed, and the caller holds the table's lock, so no other reference exists.
    Some(unsafe { std::slice::from_raw_parts_mut(table.slots, SLOTS) })
}

/// The traced sizes include `size`.
fn traced(size: usize) -> bool {
    TRACE_SIZES
        .iter()
        .any(|traced| traced.load(Ordering::Relaxed) == size)
}

/// Records a block [`Accounting`](crate::budget) allocated.
pub(crate) fn allocated(ptr: *mut u8, size: usize) {
    guarded(|| {
        let thread = THREAD.with(|thread| {
            if thread.get() == 0 {
                thread.set(NEXT_THREAD.fetch_add(1, Ordering::Relaxed));
            }
            thread.get()
        });
        let ptr = ptr as usize;
        {
            let mut table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
            if table.len >= SLOTS / 4 * 3 {
                table.missed += 1;
                return;
            }
            let Some(slots) = slots(&mut table) else {
                return;
            };
            let mut at = home(ptr);
            while slots[at].ptr != 0 && slots[at].ptr != ptr {
                at = (at + 1) & (SLOTS - 1);
            }
            let fresh = slots[at].ptr == 0;
            slots[at] = Slot {
                ptr,
                size: u32::try_from(size).unwrap_or(u32::MAX),
                thread,
            };
            if fresh {
                table.len += 1;
            }
        }
        if traced(size) {
            let trace = Backtrace::force_capture();
            TRACES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_with(HashMap::new)
                .insert(ptr, trace);
        }
    });
}

/// Drops a block [`Accounting`](crate::budget) freed.
pub(crate) fn freed(ptr: *mut u8) {
    guarded(|| {
        let ptr = ptr as usize;
        let size = {
            let mut table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(slots) = slots(&mut table) else {
                return;
            };
            let mask = SLOTS - 1;
            let mut hole = home(ptr);
            while slots[hole].ptr != ptr {
                if slots[hole].ptr == 0 {
                    return;
                }
                hole = (hole + 1) & mask;
            }
            let size = slots[hole].size as usize;
            // Backward shift: a later block of the same run moves into the hole when its own home
            // is not between the hole and where it is now.
            let mut at = hole;
            loop {
                at = (at + 1) & mask;
                if slots[at].ptr == 0 {
                    break;
                }
                let from = home(slots[at].ptr);
                if (at.wrapping_sub(from) & mask) >= (at.wrapping_sub(hole) & mask) {
                    slots[hole] = slots[at];
                    hole = at;
                }
            }
            slots[hole] = Slot {
                ptr: 0,
                size: 0,
                thread: 0,
            };
            table.len -= 1;
            size
        };
        if traced(size) {
            let gone = TRACES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
                .and_then(|traces| traces.remove(&ptr));
            drop(gone);
        }
    });
}

/// Reads `NVS_BLOCKS_TRACE` into the traced sizes, once.
fn arm() {
    static ARMED: std::sync::Once = std::sync::Once::new();
    ARMED.call_once(|| {
        let sizes = std::env::var("NVS_BLOCKS_TRACE").unwrap_or_default();
        let parsed = sizes
            .split(',')
            .filter_map(|size| size.trim().parse::<usize>().ok());
        for (slot, size) in TRACE_SIZES.iter().zip(parsed) {
            slot.store(size, Ordering::Relaxed);
        }
    });
}

/// Writes every live block to `path` and returns how many there are. Each line is
/// `<address hex> <size> <thread>`, and a traced block's line ends with ` #<n>`. After the
/// blocks, a `missed <n>` line counts the blocks a full table did not record, and each distinct
/// backtrace follows under its `#<n>` line. The first call also starts tracing the sizes
/// `NVS_BLOCKS_TRACE` names.
///
/// # Errors
///
/// Fails where `path` cannot be written.
pub fn dump(path: &Path) -> std::io::Result<usize> {
    // The dump's own allocations are not recorded, and every other thread waits on the lock
    // only while the live blocks are copied.
    BUSY.with(|busy| busy.set(true));
    arm();
    let (live, missed) = {
        let mut table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
        let missed = table.missed;
        let live: Vec<Slot> = slots(&mut table)
            .map(|slots| slots.iter().filter(|slot| slot.ptr != 0).copied().collect())
            .unwrap_or_default();
        (live, missed)
    };
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut text = String::new();
    {
        let traces = TRACES.lock().unwrap_or_else(PoisonError::into_inner);
        for slot in &live {
            let _ = write!(text, "{:x} {} {}", slot.ptr, slot.size, slot.thread);
            if let Some(trace) = traces.as_ref().and_then(|traces| traces.get(&slot.ptr)) {
                let next = named.len();
                let id = *named.entry(trace.to_string()).or_insert(next);
                let _ = write!(text, " #{id}");
            }
            text.push('\n');
        }
    }
    let _ = writeln!(text, "missed {missed}");
    let mut traces: Vec<(usize, String)> = named.into_iter().map(|(t, id)| (id, t)).collect();
    traces.sort_unstable_by_key(|(id, _)| *id);
    for (id, trace) in traces {
        let _ = writeln!(text, "#{id}\n{trace}");
    }
    let written = std::fs::write(path, text).map(|()| live.len());
    BUSY.with(|busy| busy.set(false));
    written
}
