//! A table of every live block, for finding the owner of a live-heap step at rest. Only a build
//! with the `blocks` feature records blocks, and no default build does. A test build has the module
//! without the feature, for its own tests, and nothing records there.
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
//! to run a probe, which is why only named sizes take one. `NVS_BLOCKS_TRACE=all` traces every
//! size, for a growth test that runs a few operations after its first rest and has one CI run to
//! name the sites. A dump resolves each traced block's backtrace once and keeps the text.
//!
//! **A thread that panics takes no backtrace.** Under `RUST_BACKTRACE=1` the panic hook resolves
//! the panic's backtrace while it holds `std`'s backtrace lock, and that lock is not reentrant. A
//! capture for a block the hook allocates waited on it forever: a growth test that failed under
//! this feature hung at its own assertion, past every line it printed. The block is still
//! recorded, without a site.
//!
//! **Each thread is named in the dump.** A thread's first recorded block also takes the backtrace
//! of where that thread is, and a thread-local drops that record when the thread's storage goes,
//! so a thread that ended leaves nothing in the live heap. The dump writes one `thread` line per
//! live thread, labelled by the outermost frame of a Novis crate in that backtrace. A block keeps
//! the number of the thread that allocated it after that thread ended, and such a thread has no
//! line. [`diff`] reads two dumps and names the threads alive at each and
//! the allocation sites whose live bytes differ, which is what a growth test prints when it fails.
//! `tools/nv/lib/blocks.ts` reads the same format for `bun nv serve-mem --blocks`.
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
//! free and resize, one backtrace capture per traced allocation and one per thread. That is why
//! it is a feature.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};

/// The table's slots, a power of two. A table more than three quarters full records no more
/// blocks and counts each one it missed. A compile of the 16-copy tree holds more than six
/// million blocks at its peak, so the table has room for 25 million.
///
/// A test build has 1,024, so that one test can fill the table.
const SLOTS: usize = if cfg!(test) { 1 << 10 } else { 1 << 25 };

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

#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
static TABLE: Mutex<Table> = Mutex::new(Table {
    slots: std::ptr::null_mut(),
    len: 0,
    missed: 0,
});

/// The traced sizes, 0 for an unused entry.
static TRACE_SIZES: [AtomicUsize; TRACED] = [const { AtomicUsize::new(0) }; TRACED];

/// Set by `NVS_BLOCKS_TRACE=all`: every size is traced.
static TRACE_ALL: AtomicBool = AtomicBool::new(false);

/// A traced block's backtrace: as captured, or once a dump resolved it, its text.
enum Traced {
    Raw(Backtrace),
    Text(Arc<str>),
}

/// The backtrace of each live traced block, by address.
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
static TRACES: Mutex<Option<HashMap<usize, Traced>>> = Mutex::new(None);

/// Each resolved backtrace's text once, shared by every block that has it.
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
static TEXTS: Mutex<Option<HashSet<Arc<str>>>> = Mutex::new(None);

/// A live thread that recorded a block: where it was at its first record, and on Unix its
/// `pthread_t`, kept as a `usize`, whose name the dump reads.
struct Record {
    start: Backtrace,
    #[cfg(unix)]
    handle: usize,
}

/// Each live thread that recorded a block, by its number.
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
static THREADS: Mutex<BTreeMap<u32, Record>> = Mutex::new(BTreeMap::new());

/// The next thread number.
static NEXT_THREAD: AtomicU32 = AtomicU32::new(1);

/// Drops its thread's record from [`THREADS`] when the thread's storage goes.
struct Ends(Cell<u32>);

impl Drop for Ends {
    fn drop(&mut self) {
        let number = self.0.get();
        let gone = THREADS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&number);
        drop(gone);
    }
}

thread_local! {
    /// Set while this thread records or dumps, so the table's own allocations are not recorded.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// This thread's number in the dump, 0 before its first record.
    static THREAD: Cell<u32> = const { Cell::new(0) };
    /// This thread's [`Ends`], registered at its first record.
    static ENDS: Ends = const { Ends(Cell::new(0)) };
}

/// This thread's number, given and recorded in [`THREADS`] at its first record. A thread whose
/// first record comes after its storage went gets a number and no record.
fn this_thread() -> u32 {
    let number = THREAD.with(Cell::get);
    if number != 0 {
        return number;
    }
    let number = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
    THREAD.with(|thread| thread.set(number));
    if ENDS.try_with(|ends| ends.0.set(number)).is_ok() {
        let record = Record {
            start: if std::thread::panicking() {
                Backtrace::disabled()
            } else {
                Backtrace::force_capture()
            },
            #[cfg(unix)]
            handle: own_handle(),
        };
        THREADS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(number, record);
    }
    number
}

/// The calling thread's `pthread_t`, as a `usize`.
#[cfg(unix)]
fn own_handle() -> usize {
    #[expect(
        unsafe_code,
        reason = "`pthread_self` reads the calling thread's handle and cannot fail"
    )]
    // SAFETY: `pthread_self` has no precondition.
    let handle = unsafe { libc::pthread_self() };
    #[expect(
        clippy::as_conversions,
        reason = "`pthread_t` is an integer on Linux and a pointer on macOS, and both fit a `usize`"
    )]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the lint fires only where `pthread_t` is an integer, which is a pointer's size"
    )]
    let handle = handle as usize;
    handle
}

/// The name the operating system has for the live thread `handle`, where it has one.
#[cfg(unix)]
fn os_name(handle: usize) -> Option<String> {
    let mut name = [0_u8; 64];
    #[expect(
        clippy::as_conversions,
        reason = "the `usize` was a `pthread_t`, an integer on Linux and a pointer on macOS"
    )]
    let handle = handle as libc::pthread_t;
    #[expect(
        unsafe_code,
        reason = "the handle is a live thread's: its record leaves `THREADS`, whose lock the \
                  caller holds, before the thread ends; the name is at most `name.len()` bytes"
    )]
    // SAFETY: the caller holds `THREADS`' lock, and the thread removes its record under that
    // lock before it ends, so `handle` names a running thread. The buffer is `name.len()` bytes.
    let status = unsafe { libc::pthread_getname_np(handle, name.as_mut_ptr().cast(), name.len()) };
    let end = name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(name.len());
    let name = String::from_utf8_lossy(name.get(..end).unwrap_or(&[])).into_owned();
    (status == 0 && !name.is_empty()).then_some(name)
}

/// A thread's label: its name where the operating system has one, or else [`label_of`] its
/// first record's backtrace. The caller holds `THREADS`' lock.
fn label_of_record(record: &Record) -> String {
    #[cfg(unix)]
    if let Some(name) = os_name(record.handle) {
        return name;
    }
    label_of(&record.start.to_string())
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
    TRACE_ALL.load(Ordering::Relaxed)
        || TRACE_SIZES
            .iter()
            .any(|traced| traced.load(Ordering::Relaxed) == size)
}

/// Records a block [`Accounting`](crate::budget) allocated.
pub(crate) fn allocated(ptr: *mut u8, size: usize) {
    guarded(|| {
        let thread = this_thread();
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
        if traced(size) && !std::thread::panicking() {
            let trace = Traced::Raw(Backtrace::force_capture());
            let replaced = TRACES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_with(HashMap::new)
                .insert(ptr, trace);
            drop(replaced);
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
        if sizes.trim() == "all" {
            TRACE_ALL.store(true, Ordering::Relaxed);
            return;
        }
        let parsed = sizes
            .split(',')
            .filter_map(|size| size.trim().parse::<usize>().ok());
        for (slot, size) in TRACE_SIZES.iter().zip(parsed) {
            slot.store(size, Ordering::Relaxed);
        }
    });
}

/// The text of `trace`, resolved once: a raw backtrace is resolved, kept as text in [`TEXTS`]
/// and replaced by it.
fn text_of(trace: &mut Traced) -> Arc<str> {
    match trace {
        Traced::Text(text) => Arc::clone(text),
        Traced::Raw(raw) => {
            let resolved: Arc<str> = Arc::from(raw.to_string());
            let mut texts = TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
            let texts = texts.get_or_insert_with(HashSet::new);
            let text = match texts.get(&resolved) {
                Some(kept) => Arc::clone(kept),
                None => {
                    texts.insert(Arc::clone(&resolved));
                    resolved
                }
            };
            *trace = Traced::Text(Arc::clone(&text));
            text
        }
    }
}

/// A frame of the capture, the allocator or the standard collections, which every backtrace
/// starts with and which names no owner.
fn allocator_frame(name: &str) -> bool {
    let name = name.trim_start_matches('<');
    [
        "std::",
        "alloc::",
        "core::",
        "hashbrown::",
        "nvs_runtime::blocks",
        "nvs_runtime::budget",
        "nvs_runtime::_::",
        "__rust",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

/// The entry the compiler calls for every allocation: `__rust_alloc`, `__rust_realloc`,
/// `__rust_alloc_zeroed` or `__rust_dealloc`. Linux names it `__rustc::__rust_alloc`, and a
/// Mach-O symbol may keep one more leading underscore, so the last path segment is compared with
/// its underscores trimmed. `__rust_begin_short_backtrace` and `__rust_try` sit at the bottom of
/// every thread's stack and are not entries.
fn allocator_entry(name: &str) -> bool {
    let last = name.rsplit("::").next().unwrap_or(name);
    matches!(
        last.trim_start_matches('_'),
        "rust_alloc" | "rust_realloc" | "rust_alloc_zeroed" | "rust_dealloc"
    )
}

/// The function names of a backtrace's text, from the first frame past the allocator.
///
/// The frames end at the first allocator entry ([`allocator_entry`]) where it is in the trace,
/// and then at the first frame [`allocator_frame`] does not name. macOS resolves a frame to its
/// name alone, `alloc` or `{closure#0}`, with no module path, so on macOS only the entry
/// tells the capture's and the allocator's frames from the owner's.
fn own_frames(trace: &str) -> Vec<&str> {
    let names: Vec<&str> = trace
        .lines()
        .filter_map(|line| {
            let (number, name) = line.trim_start().split_once(": ")?;
            number.parse::<usize>().ok().map(|_| name.trim())
        })
        .collect();
    let past_entry = names
        .iter()
        .position(|name| allocator_entry(name))
        .map_or(0, |entry| entry + 1);
    let first = names[past_entry..]
        .iter()
        .position(|name| !allocator_frame(name))
        .map_or(past_entry, |offset| past_entry + offset);
    names[first..].to_vec()
}

/// A thread's label: the outermost frame of a Novis crate where it was at its first record, or
/// the outermost frame where none is.
fn label_of(start: &str) -> String {
    let frames = own_frames(start);
    frames
        .iter()
        .rev()
        .find(|name| name.trim_start_matches('<').starts_with("nvs"))
        .or_else(|| frames.last())
        .map_or_else(|| "?".to_owned(), |name| (*name).to_owned())
}

/// Writes every live block to `path` and returns how many there are. Each line is
/// `<address hex> <size> <thread>`, and a traced block's line ends with ` #<n>`. A
/// `thread <n> <label>` line follows for each live thread that recorded a block. Then a
/// `missed <n>` line counts the blocks a full table did not record, and each distinct backtrace
/// follows under its `#<n>` line. The first call also starts tracing the sizes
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
    let mut named: HashMap<Arc<str>, usize> = HashMap::new();
    let mut text = String::new();
    {
        let mut traces = TRACES.lock().unwrap_or_else(PoisonError::into_inner);
        for slot in &live {
            let _ = write!(text, "{:x} {} {}", slot.ptr, slot.size, slot.thread);
            if let Some(trace) = traces.as_mut().and_then(|traces| traces.get_mut(&slot.ptr)) {
                let next = named.len();
                let id = *named.entry(text_of(trace)).or_insert(next);
                let _ = write!(text, " #{id}");
            }
            text.push('\n');
        }
    }
    {
        let threads = THREADS.lock().unwrap_or_else(PoisonError::into_inner);
        for (number, record) in threads.iter() {
            let _ = writeln!(text, "thread {number} {}", label_of_record(record));
        }
    }
    let _ = writeln!(text, "missed {missed}");
    let mut traces: Vec<(usize, Arc<str>)> = named.into_iter().map(|(t, id)| (id, t)).collect();
    traces.sort_unstable_by_key(|(id, _)| *id);
    for (id, trace) in traces {
        let _ = writeln!(text, "#{id}\n{trace}");
    }
    let written = std::fs::write(path, text).map(|()| live.len());
    BUSY.with(|busy| busy.set(false));
    written
}

/// One dump read back: each live block by `address size thread` with its backtrace's text, and
/// each live thread's label.
struct Read {
    blocks: HashMap<String, (i64, u32, Option<String>)>,
    threads: BTreeMap<u32, String>,
}

/// Reads the dump at `path`, or an empty one where it cannot be read.
fn read(path: &Path) -> Read {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines = text.lines();
    let mut blocks = Vec::new();
    let mut threads = BTreeMap::new();
    for line in lines.by_ref() {
        if line.starts_with("missed ") {
            break;
        }
        if let Some(rest) = line.strip_prefix("thread ") {
            let (number, label) = rest.split_once(' ').unwrap_or((rest, "?"));
            if let Ok(number) = number.parse() {
                threads.insert(number, label.to_owned());
            }
            continue;
        }
        let parts: Vec<&str> = line.split(' ').collect();
        if let [address, size, thread, rest @ ..] = parts.as_slice()
            && let (Ok(size), Ok(thread)) = (size.parse::<i64>(), thread.parse::<u32>())
        {
            let id = rest.first().map(|id| (*id).to_owned());
            blocks.push((format!("{address} {size} {thread}"), size, thread, id));
        }
    }
    let mut traces: HashMap<String, String> = HashMap::new();
    let mut id = String::new();
    for line in lines {
        if line.starts_with('#') && line[1..].parse::<usize>().is_ok() {
            id = line.to_owned();
            traces.insert(id.clone(), String::new());
        } else if let Some(body) = traces.get_mut(&id) {
            body.push_str(line);
            body.push('\n');
        }
    }
    let blocks = blocks
        .into_iter()
        .map(|(key, size, thread, id)| {
            let trace = id.and_then(|id| traces.get(&id).cloned());
            (key, (size, thread, trace))
        })
        .collect();
    Read { blocks, threads }
}

/// How many frames of a site [`diff`] prints. On macOS a frame of the standard collections has
/// no path, so it is not skipped, and a site needs more frames to reach its owner.
const SITE_FRAMES: usize = 16;

/// How many sites [`diff`] prints. A difference of a few hundred bytes on macOS spreads over
/// about 40 sites of 48 and 64 bytes, and every one of them is needed to name its cause.
const SITES: usize = 48;

/// The difference between the dumps at `before` and `after`, as lines to print beside a growth
/// test's failure: the threads alive at each dump, then the allocation sites whose live bytes
/// differ, the largest change first. A site is the thread that allocated a traced block and the
/// first [`SITE_FRAMES`] frames past the allocator, or the size and thread of an untraced one.
/// A thread that is not alive at the block's own reading is `ended`.
#[must_use]
pub fn diff(before: &Path, after: &Path) -> String {
    let before = read(before);
    let after = read(after);
    let mut out = String::new();
    for (when, dump) in [("first", &before), ("second", &after)] {
        let alive: Vec<String> = dump
            .threads
            .iter()
            .map(|(number, label)| format!("{number} {label}"))
            .collect();
        let _ = writeln!(
            out,
            "threads alive at the {when} reading ({}):\n  {}",
            alive.len(),
            alive.join("\n  ")
        );
    }
    let mut sites: HashMap<String, (i64, i64)> = HashMap::new();
    let mut count = |dump: &Read, other: &Read, sign: i64| {
        for (key, (size, thread, trace)) in &dump.blocks {
            if other.blocks.contains_key(key) {
                continue;
            }
            let label = dump.threads.get(thread).map_or("ended", String::as_str);
            let site = trace.as_deref().map_or_else(
                || format!("untraced {size} B on thread {thread} {label}"),
                |trace| {
                    let frames = own_frames(trace);
                    format!(
                        "on thread {thread} {label}\n    {}",
                        frames[..frames.len().min(SITE_FRAMES)].join("\n    ")
                    )
                },
            );
            let entry = sites.entry(site).or_default();
            entry.0 += sign * size;
            entry.1 += sign;
        }
    };
    count(&after, &before, 1);
    count(&before, &after, -1);
    let mut sites: Vec<(String, (i64, i64))> = sites
        .into_iter()
        .filter(|(_, (bytes, _))| *bytes != 0)
        .collect();
    sites.sort_by_key(|(site, (bytes, _))| (std::cmp::Reverse(bytes.abs()), site.clone()));
    let net: i64 = sites.iter().map(|(_, (bytes, _))| bytes).sum();
    let _ = writeln!(
        out,
        "allocation sites whose live bytes differ ({} sites, {net:+} bytes):",
        sites.len()
    );
    for (site, (bytes, blocks)) in sites.iter().take(SITES) {
        let _ = writeln!(out, "  {bytes:+} bytes in {blocks:+} blocks at\n    {site}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trace the way macOS resolves it: each frame by its name alone, with no module path.
    #[test]
    fn a_trace_without_paths_starts_past_the_allocator_entry() {
        let trace = "   0: {closure#0}\n   1: guarded<nvs_runtime::blocks::allocated::{closure_env#0}>\n   2: allocated\n   3: alloc\n   4: __rust_alloc\n   5: grow_one<u8>\n   6: answer\n";
        assert_eq!(own_frames(trace), ["grow_one<u8>", "answer"]);
    }

    /// A trace the way Linux and Windows resolve it: each frame by its full path.
    #[test]
    fn a_trace_with_paths_starts_at_the_first_owner_frame() {
        let trace = "   0: nvs_runtime::blocks::allocated\n   1: __rust_alloc\n   2: alloc::raw_vec::RawVec<T>::grow_one\n   3: nvs_cli::reload_endpoint::answer\n";
        assert_eq!(own_frames(trace), ["nvs_cli::reload_endpoint::answer"]);
    }

    /// A thread's own stack ends in `__rust_begin_short_backtrace`, which is not the allocator's
    /// entry, and Linux names the entry with a path.
    #[test]
    fn a_site_starts_past_the_first_allocator_entry() {
        let trace = "   0: try_with<nvs_runtime::budget::PerThread>\n   1: __rustc::__rust_alloc\n   2: alloc::alloc::alloc\n   3: nvs::reload_endpoint::answer\n   4: __rust_begin_short_backtrace<nvs::reload_endpoint::accept::{closure_env#0}, ()>\n   5: {closure#0}<nvs::reload_endpoint::accept::{closure_env#0}, ()>\n   6: ___rust_try\n";
        assert_eq!(
            own_frames(trace),
            [
                "nvs::reload_endpoint::answer",
                "__rust_begin_short_backtrace<nvs::reload_endpoint::accept::{closure_env#0}, ()>",
                "{closure#0}<nvs::reload_endpoint::accept::{closure_env#0}, ()>",
                "___rust_try"
            ]
        );
    }

    /// A trace with no allocator frame keeps every frame.
    #[test]
    fn a_trace_without_the_allocator_keeps_every_frame() {
        assert_eq!(own_frames("   0: main\n"), ["main"]);
    }

    /// An address for the table, which never reads what is there.
    fn made_up(address: usize) -> *mut u8 {
        std::ptr::without_provenance_mut(address)
    }

    /// `count` made-up addresses whose probe starts at the slot `at`.
    fn starting_at(at: usize, count: usize) -> Vec<usize> {
        (1_usize..)
            .map(|step| step << 4)
            .filter(|&address| home(address) == at)
            .take(count)
            .collect()
    }

    /// What a dump says now: the addresses in ascending order, the text, and the parsed form.
    fn dumped(path: &Path) -> (Vec<usize>, String, Read) {
        let count = dump(path).expect("the scratch folder takes the dump");
        let parsed = read(path);
        let mut addresses: Vec<usize> = parsed
            .blocks
            .keys()
            .filter_map(|key| usize::from_str_radix(key.split(' ').next()?, 16).ok())
            .collect();
        addresses.sort_unstable();
        assert_eq!(addresses.len(), count, "the dump has a line per block");
        let text = std::fs::read_to_string(path).expect("the dump was just written");
        (addresses, text, parsed)
    }

    /// The table has each live block once and no freed one: after a free in the middle of a run of
    /// probes, across the table's end, past its limit, and for a thread that ended.
    ///
    /// One case, because the table is the process's. Nothing else records in a test build.
    #[test]
    fn the_table_has_every_live_block_and_no_freed_one() {
        let dir = nvs_repo::scratch("blocks-table");
        let path = dir.join("dump.txt");
        assert!(dumped(&path).0.is_empty(), "nothing recorded yet");

        // Two homes that share one run, which starts in the table's last slot but one and so goes
        // on at its first slot.
        let first = starting_at(SLOTS - 2, 3);
        let second = starting_at(SLOTS - 1, 2);
        let mut run = vec![second[0], first[1], second[1], first[2], first[0]];
        for address in [first[0], second[0], first[1], second[1], first[2]] {
            allocated(made_up(address), 64);
        }
        while !run.is_empty() {
            freed(made_up(run.remove(0)));
            let mut left = run.clone();
            left.sort_unstable();
            assert_eq!(dumped(&path).0, left);
        }

        // A traced block has its backtrace, and an untraced one has none.
        TRACE_SIZES[0].store(48, Ordering::Relaxed);
        allocated(made_up(0x10), 48);
        allocated(made_up(0x20), 64);
        let (_, _, parsed) = dumped(&path);
        let mut traced: Vec<(i64, bool)> = parsed
            .blocks
            .values()
            .map(|(size, _, trace)| (*size, trace.is_some()))
            .collect();
        traced.sort_unstable();
        assert_eq!(traced, [(48, true), (64, false)]);
        freed(made_up(0x10));
        freed(made_up(0x20));
        TRACE_SIZES[0].store(0, Ordering::Relaxed);
        assert!(
            TRACES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(HashMap::is_empty),
            "a freed block keeps no backtrace"
        );

        // The table stops at three quarters, counts what it did not record, and still frees.
        let limit = SLOTS / 4 * 3;
        let many: Vec<usize> = (1..=limit + 5).map(|step| step << 4).collect();
        for &address in &many {
            allocated(made_up(address), 32);
        }
        let (addresses, text, _) = dumped(&path);
        assert_eq!(addresses, many[..limit]);
        assert!(text.contains("\nmissed 5\n"), "the missed blocks count");
        for &address in &many {
            freed(made_up(address));
        }
        assert!(dumped(&path).0.is_empty(), "every block was freed");

        // A thread has a line while it runs and none once it ended, and its block stays.
        let inside = dir.join("inside.txt");
        let number = std::thread::spawn(move || {
            allocated(made_up(0x30), 16);
            let number = this_thread();
            let (_, _, parsed) = dumped(&inside);
            assert!(
                parsed.threads.contains_key(&number),
                "a live thread has a line"
            );
            number
        })
        .join()
        .expect("the thread records and dumps");
        let (addresses, _, parsed) = dumped(&path);
        assert_eq!(addresses, [0x30], "the block outlives its thread");
        assert!(
            !parsed.threads.contains_key(&number),
            "an ended thread has no line"
        );
        freed(made_up(0x30));
    }
}
