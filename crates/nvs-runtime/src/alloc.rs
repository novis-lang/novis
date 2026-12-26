//! Novis's own allocator: a per-thread cache of small blocks in front of
//! [`Backing`], the heap every block comes from.
//!
//! A small allocation's round trip to the platform heap is the dominant cost
//! of making it. A string, an array header and a small object are all in that
//! size range, so the platform heap is on the request path several times per
//! statement. `benches/abi-probe`'s
//! `an_allocation_round_trip_stays_in_the_pooled_cost_class` holds the cached
//! round trip below the platform heap's.
//!
//! `rule:security/arena-is-an-ownership-root` is the home of the decision
//! that a request allocates from an arena of its own;
//! this is the half of it that needs no per-request accounting and no
//! [`Ctx`](crate::Ctx). The per-request memory ceiling is enforced at
//! [`affordable`](crate::affordable), not here.
//!
//! # What it spends
//!
//! Per `rule:programs/memory-priority`'s *Say what
//! you spend*: a bounded per-**thread** cache of freed blocks — 16 classes of
//! 16 bytes up to 256, each holding at most 512 blocks, so at most 1,114,112
//! bytes (about 1.06 MiB) on a thread that has filled every class. It is
//! never per request and never grows with requests served, which is the
//! O(in-flight) rule AGENTS.md's priority ordering states. Blocks are not
//! returned to the platform on thread exit by themselves, because the cache
//! holds no `Drop` type (see
//! below). A thread that ends keeps its blocks until the process ends, unless
//! it calls [`release_cache`] first, through
//! [`crate::budget::release_pooled_blocks`] or
//! [`crate::budget::run_then_release_pooled_blocks`]. Every thread that ends
//! before the process does runs its body through the second, or the blocks of
//! every such thread it ever ran add up. The second also shuts the cache
//! ([`shut_cache`]), so the frees of the thread's own end reach the heap too.
//!
//! Under the cache, mimalloc keeps a heap per thread in an optimized build.
//! Measured idle on Linux, each added worker thread raised the server's
//! `RssAnon` by about 0.23 MB, cache and heap together, and a one-worker
//! server held 7.6 MB where glibc held 10.7 MB. That heap returns its empty
//! pages to the system, so it too is O(in-flight) and never O(served).
//!
//! The free-list checks (*The pool checks its own free lists* below) cost one
//! XOR pair and one compare on each pooled allocation and each pooled free, one
//! word per thread for the key, and one OS random call per thread that ever
//! frees a small block. They add no memory per request.
//!
//! The cache's free-list heads are 256 bytes of `budget`'s per-thread
//! storage, beside the memory counters, and add no lookup of their own: the
//! registered allocator looks that storage up once per allocation, free or
//! resize, and takes the cache and the counters from the same lookup.
//!
//! # The one trap
//!
//! The `thread_local!` that holds the cache (`budget`'s `THREAD`) **must** be
//! `const`-initialized and hold no `Drop` type. A lazily-initialized thread local allocates its own state, and one
//! with a destructor registers that destructor — both from inside the
//! allocator, which is the recursion [`counting_alloc`](crate::counting_alloc)'s
//! own header describes. `Cell<*mut u8>` and `Cell<u32>` are neither.
//!
//! # Why every cached block carries one canonical layout
//!
//! A block is allocated from [`Backing`] with its **class's** layout — the full
//! class size, aligned to 16 — rather than the caller's. That is what makes
//! recycling sound: a popped block satisfies any request in its class, and the
//! layout handed back to [`Backing`] when the cache is full is the one it was
//! allocated with, which [`GlobalAlloc`] requires. It is also why an alignment
//! over 16 is never pooled.
//!
//! # Why it is registered only in optimized builds
//!
//! `crates/nvs-runtime/src/lib.rs` registers `budget::Accounting` as the
//! `#[global_allocator]` in every non-test build, and it forwards to this
//! cache only in builds **that have `debug_assertions` off** and the
//! `sanitizer` feature off. Every other build forwards to the platform heap.
//! A recycled block is a block valgrind never sees freed, so pooling in a debug build would
//! blunt exactly the tool this repository checks its refcount protocol with —
//! `tools/leak-check.sh` and `tools/wsl-acceptance.sh`'s memory leg both build
//! `-p nvs-cli` in debug, and the playbook's "exit 127 is a double release"
//! signal is the same instrument. A leak is unaffected either way (a value
//! that is never released never enters the cache, so it is still *definitely
//! lost*), but a use-after-free inside a recycled block is not, and security
//! outranks latency. The gain above is a release-build effect, the guard
//! that holds it (`benches/abi-probe/tests/perf_guards.rs`) is a
//! release-only test, and a test build always pools, so this module's own
//! tests exercise the free list in either profile. A `cfg(test)` build goes
//! further: [`counting_alloc::Counting`](crate::counting_alloc) is registered
//! there and forwards to [`Pooled`], a test-only door to this cache, so every guard that
//! measures bytes measures the shape the release build has. The counters sit
//! outside the cache, so a leak is still a block that never reaches `dealloc`.
//!
//! # The backing
//!
//! [`Backing`] is mimalloc, built in secure mode, in every build that has
//! `debug_assertions` off, the `sanitizer` feature off and is not run under
//! Miri. That includes a release test build, so the cost guards measure the
//! heap that ships. Every other build takes [`System`](std::alloc::System):
//! valgrind and ASAN must see every free, and Miri cannot run C code. Only
//! the pool's backing changes. `budget::Accounting` stays in front of it, and
//! a debug build's allocations go to the platform heap without the pool.
//!
//! glibc's arenas kept memory a replaced program had freed: over sixty
//! development-mode reloads, a server's `RssAnon` on Linux rose by 264 to
//! 267 MB. On mimalloc the same run rose by 76 to 150 MB and grew about
//! 0.1 MB per reload after the twentieth, because mimalloc returns freed
//! pages to the system on every platform. `bun nv serve-mem`'s `flat-reloads`
//! check holds that bound.
//! Secure mode (`MI_SECURE` 4, which the crate's `secure` feature sets) keeps
//! the checks glibc makes: its free lists are encoded and a double free is
//! detected. It adds guard pages and a random allocation order. It is built
//! with `MI_NO_THP`, so it never asks Linux for transparent huge pages: with
//! them, an idle server kept about 690 MB of 2 MB pages after its boot compile.
//! [`stop_on_heap_errors`] makes every such detection stop the process, as
//! glibc's `free(): double free detected` does. C libraries linked into the
//! binary, such as SQLite, call `malloc` and stay on the platform heap.
//!
//! mimalloc's checks cover only the blocks it holds: a large block, and a
//! small block once the pool hands it back. A small block in the pool's cache
//! is not mimalloc's, so the pool checks its own lists, as the next section
//! says.
//!
//! # The pool checks its own free lists
//!
//! `rule:security/the-allocators-pool-checks-its-free-list` is the home of
//! this decision. Each freed block's first word stores its next pointer as
//! `next ^ key ^ block`, the encoding mimalloc's secure mode uses. The key is
//! per thread, random from the OS, and odd. A pop decodes the word and checks
//! it before the list follows it (`next_is_sound`): null exactly on the last
//! block, otherwise 16-aligned, at or above 64 KiB and, on a 64-bit target,
//! with its top eight bits clear. The key is odd, so a plain aligned pointer
//! written over a freed block always decodes to an odd one and fails. A push
//! of the block that is already its class's head is a block freed twice in a
//! row. Either finding writes one `heap corruption:` line to standard error
//! and aborts, as `on_heap_error` does. A block freed twice with other frees
//! between is caught only where its encoding is later followed and fails.
//! Walking the list on every free would catch it too, at O(list) per free, so
//! it is not done. No check reads the memory a decoded pointer names.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::ptr;

/// The heap the pool takes blocks from and gives them back to: mimalloc in
/// secure mode in an optimized build, as the module doc's *The backing* says.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
use mimalloc::MiMalloc as Backing;
/// The heap the pool takes blocks from and gives them back to: the platform
/// heap, where a checker must see every free.
#[cfg(not(all(not(debug_assertions), not(feature = "sanitizer"), not(miri))))]
use std::alloc::System as Backing;

/// Makes the process stop when mimalloc detects a corrupted heap: a double
/// free, an invalid pointer freed, or damaged metadata or free lists.
///
/// mimalloc's own default stops only on damaged metadata. After a detected
/// double free it prints a message, ignores that free and goes on, although
/// the block's first free has already happened and a reader may still hold it.
/// Security outranks one process's uptime, so every such report aborts, as
/// glibc does. Running out of memory and an oversized request are not
/// corruption: mimalloc returns null for them, and Rust's own handling runs.
///
/// Call it once, first thing in `main`. A build on the platform heap has no
/// handler to install, and there it does nothing.
pub(crate) fn stop_on_heap_errors() {
    #[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
    #[expect(
        unsafe_code,
        reason = "`mi_register_error` stores a function pointer and an argument \
                  it hands back unread; the handler below is `extern \"C\"`, never \
                  unwinds, and reads neither the argument nor any heap state"
    )]
    unsafe {
        libmimalloc_sys::mi_register_error(Some(on_heap_error), ptr::null_mut());
    }
}

/// Gives every page that freed memory left empty back to the system now.
///
/// mimalloc returns a freed page about a second after the free (v3's
/// `purge_delay` of 1000 ms times an `arena_purge_mult` of 1). It does so only
/// inside a later call into the allocator, when a thread of the process frees
/// or retires a page. So a server that compiled a program and then waits keeps
/// the compile's memory: a development server held about
/// 330 MB after its boot compile, and 215 MB once it was returned. So the
/// server calls this once after each compile. It costs one pass over the heap
/// and a system call per run of empty pages, and is never on a request's path
/// except a path's first compile. A build on the platform heap does nothing.
///
/// On Linux with glibc it also calls `malloc_trim(0)`. C code linked into
/// the binary, such as the bundled SQLite, allocates through glibc's
/// `malloc`, and glibc keeps a freed page in the arena of the thread that
/// used it. Measured with `bun nv serve-mem --linux --copies 16 --rest`:
/// the burst that first ran a scheduled job's queries on a blocking thread
/// left two such arenas 650 KiB more resident, at every rest after it.
/// Cost: one pass over glibc's arenas, a handful of mappings.
///
/// mimalloc gives freed memory back in a purge about 10 ms after the free,
/// and a thread that waits runs no purge. Two kinds of purge were left
/// waiting at rest. Measured with `bun nv serve-mem --copies 16 --rest
/// --bursts 10` on Windows and Linux, the resting private memory swung by
/// up to 25 MB at one live heap. With mimalloc's purge delay set to 0, every
/// rest read the same within 4 MB. So this function does two things:
///
/// - It collects twice. A forced collect purges each segment before it frees
///   that segment's empty pages, so the span of a page the pass frees is
///   only scheduled. The second pass purges what the first one scheduled.
/// - It holds [`COLLECT`] for the collect. A forced collect purges the freed
///   segments of every thread, but only one thread purges at a time, and a
///   forced purge that finds another one running is skipped. Every core
///   collects at the same moment when it rests, so the segments freed after
///   the purging thread's scan stayed committed.
///
/// Cost: one more pass over the thread's heap, which now has no empty page,
/// and the collects of resting threads run one after another. Neither is on
/// a request's path.
pub(crate) fn return_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu", not(miri)))]
    #[expect(
        unsafe_code,
        reason = "`malloc_trim` takes no pointer and only gives glibc's own \
                  free pages back, under glibc's own arena locks"
    )]
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
    #[expect(
        unsafe_code,
        reason = "`mi_collect` takes no pointer and reads only mimalloc's own \
                  state, which every thread may collect at any time"
    )]
    {
        let _one_at_a_time = COLLECT.lock();
        unsafe {
            libmimalloc_sys::mi_collect(true);
            libmimalloc_sys::mi_collect(true);
        }
    }
}

/// Held for each forced collect, so no forced purge finds another one running
/// and is skipped. [`return_freed_memory`] says why.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
static COLLECT: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The bytes mimalloc holds from the system for the whole process, freed
/// pages it keeps included, or `None` on the platform heap.
///
/// It is mimalloc's own count of committed memory on Linux and macOS, and
/// the process's commit charge on Windows. Beside the process's resident
/// memory, it tells memory mimalloc holds from memory something else holds.
/// It costs one atomic read, and one system call on Windows.
pub(crate) fn heap_committed() -> Option<usize> {
    #[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
    {
        let mut committed = 0usize;
        #[expect(
            unsafe_code,
            reason = "`mi_process_info` writes only through the one pointer \
                      that is not null, which points at a live local"
        )]
        unsafe {
            libmimalloc_sys::mi_process_info(
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                &raw mut committed,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
        }
        Some(committed)
    }
    #[cfg(not(all(not(debug_assertions), not(feature = "sanitizer"), not(miri))))]
    None
}

/// Gives back to the system the freed memory whose wait is over, whichever
/// thread freed it.
///
/// mimalloc keeps a freed region about 100 ms before it gives it back, and it
/// checks the wait only when a thread frees a region or collects. A server
/// that goes quiet does neither, so memory a request thread freed after the
/// last compile stays resident. On Linux, two bursts of edits on `bun nv
/// serve-mem --copies 16` kept about 1,000 MB that way. A thread that wakes on
/// its own calls this, so the memory goes back within one of its waits. It
/// costs a pass over the calling thread's small heap. A build on the platform
/// heap does nothing.
pub(crate) fn return_due_memory() {
    #[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
    #[expect(
        unsafe_code,
        reason = "`mi_collect` takes no pointer and reads only mimalloc's own \
                  state, which every thread may collect at any time"
    )]
    unsafe {
        libmimalloc_sys::mi_collect(false);
    }
}

/// `EOVERFLOW` as the C library mimalloc is compiled against defines it.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri), windows))]
const EOVERFLOW: core::ffi::c_int = 132;
/// `EOVERFLOW` as the C library mimalloc is compiled against defines it.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri), unix))]
const EOVERFLOW: core::ffi::c_int = libc::EOVERFLOW;

/// `ENOMEM`, which is 12 in every C library Novis builds against.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
const ENOMEM: core::ffi::c_int = 12;

/// The handler [`stop_on_heap_errors`] installs. mimalloc has already
/// printed what it found, so this only stops the process.
#[cfg(all(not(debug_assertions), not(feature = "sanitizer"), not(miri)))]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
extern "C" fn on_heap_error(code: core::ffi::c_int, _: *mut core::ffi::c_void) {
    if code != ENOMEM && code != EOVERFLOW {
        std::process::abort();
    }
}

/// Bytes between one size class and the next.
const CLASS_STEP: usize = 16;

/// How many size classes the cache holds.
const CLASS_COUNT: usize = 16;

/// The largest allocation the cache serves.
const MAX_POOLED: usize = CLASS_STEP * CLASS_COUNT;

/// The alignment every cached block is allocated with, and therefore the
/// largest alignment a request can carry and still be pooled.
const MAX_ALIGN: usize = 16;

/// How many freed blocks one class keeps before handing the rest back to
/// [`Backing`].
const CLASS_CAPACITY: u32 = 512;

/// One class's free list: an intrusive singly-linked list whose next pointer
/// lives in the first word of each free block, plus its length.
///
/// The first word holds the next pointer encoded, as the module doc's *The
/// pool checks its own free lists* says. The head is kept in the thread's
/// storage and is not encoded.
///
/// The length is not derivable from the list without walking it, and the cap
/// is checked on every `dealloc`, so it is stored rather than counted.
struct Class {
    head: Cell<*mut u8>,
    len: Cell<u32>,
}

/// One thread's cache: a free list per class.
///
/// It is a field of `budget`'s per-thread storage, beside the memory
/// counters, so the registered allocator looks the thread's storage up once
/// and hands this to the free lists and the counters to the arithmetic. That
/// thread-local's doc carries the module doc's *The one trap*.
/// [`budget::with_cache`](crate::budget::with_cache) is how [`Pooled`] and the
/// functions below reach it.
///
/// `key` encodes every next pointer the lists store. It is zero until the
/// thread's first `push` seeds it, and a seeded key is odd.
#[derive(Debug)]
pub(crate) struct Cache {
    classes: [Class; CLASS_COUNT],
    key: Cell<usize>,
}

impl std::fmt::Debug for Class {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Class")
            .field("len", &self.len.get())
            .finish_non_exhaustive()
    }
}

impl Cache {
    /// An empty cache, for a `const`-initialized thread-local.
    ///
    /// The empty class is an inline `const` block rather than a named
    /// constant: a `Class` holds `Cell`s, and a named constant with interior
    /// mutability is copied at each use, which is what
    /// `clippy::declare_interior_mutable_const` refuses.
    pub(crate) const fn new() -> Self {
        Self {
            classes: [const {
                Class {
                    head: Cell::new(ptr::null_mut()),
                    len: Cell::new(0),
                }
            }; CLASS_COUNT],
            key: Cell::new(0),
        }
    }

    /// The key every next pointer of this cache is encoded with, seeded on
    /// first use.
    #[inline]
    fn key(&self) -> usize {
        let key = self.key.get();
        if key != 0 {
            return key;
        }
        let seeded = seed_key(ptr::from_ref(self).addr());
        self.key.set(seeded);
        seeded
    }
}

/// A new key for one thread's cache: random bits from the OS, with the low bit
/// set so that no key is zero.
///
/// It reads the OS random source by a direct platform call, which allocates
/// nothing and takes no lock the allocator could be inside. If that call fails,
/// the key mixes the cache's address, a stack address and a counter, as
/// mimalloc's own weak fallback does.
#[cold]
#[inline(never)]
fn seed_key(cache: usize) -> usize {
    let mut bytes = [0u8; size_of::<usize>()];
    let key = if os_random(&mut bytes) {
        usize::from_ne_bytes(bytes)
    } else {
        weak_key(cache)
    };
    key | 1
}

/// Fills `bytes` from the OS random source, or answers `false`.
#[cfg(target_os = "linux")]
fn os_random(bytes: &mut [u8]) -> bool {
    #[expect(
        unsafe_code,
        reason = "`getrandom` writes at most `bytes.len()` bytes into the buffer \
                  it is given, and the buffer is that long"
    )]
    let read = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
    usize::try_from(read).is_ok_and(|read| read == bytes.len())
}

/// Fills `bytes` from the OS random source, or answers `false`.
#[cfg(target_vendor = "apple")]
fn os_random(bytes: &mut [u8]) -> bool {
    #[expect(
        unsafe_code,
        reason = "`arc4random_buf` writes exactly `bytes.len()` bytes into the \
                  buffer it is given, and the buffer is that long"
    )]
    unsafe {
        libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len());
    }
    true
}

/// Fills `bytes` from the OS random source, or answers `false`.
#[cfg(windows)]
fn os_random(bytes: &mut [u8]) -> bool {
    #[expect(
        unsafe_code,
        reason = "`ProcessPrng` writes exactly `bytes.len()` bytes into the \
                  buffer it is given, and the buffer is that long"
    )]
    let done = unsafe {
        windows_sys::Win32::Security::Cryptography::ProcessPrng(bytes.as_mut_ptr(), bytes.len())
    };
    done != 0
}

/// Fills `bytes` from the OS random source, or answers `false`: a target with
/// no call named here takes the weak key.
#[cfg(not(any(target_os = "linux", target_vendor = "apple", windows)))]
fn os_random(_: &mut [u8]) -> bool {
    false
}

/// The key when the OS random source fails: the cache's address, a stack
/// address and a process-wide counter, mixed by splitmix64's finalizer. An
/// attacker who knows the binary's layout may guess it, so it is a fallback
/// only.
fn weak_key(cache: usize) -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let local = 0u8;
    let mut mixed = (cache as u64)
        ^ (ptr::from_ref(&local).addr() as u64).rotate_left(32)
        ^ (CALLS.fetch_add(1, Ordering::Relaxed) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 31;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a key is as wide as a pointer, and on a 32-bit target its low \
                  half is as random as the whole"
    )]
    let key = mixed as usize;
    key
}

/// The lowest address a decoded next pointer may have. No target Novis builds
/// for maps user memory in the first 64 KiB.
const LOWEST_BLOCK: usize = 64 * 1024;

/// Whether `next`, decoded from the first word of a class's head block, may
/// be followed. `len` is the class's length before the pop.
///
/// Every check reads only `next` and `len`, never the memory `next` names. A
/// next pointer is null exactly on the last block. Any other is 16-aligned, at
/// or above [`LOWEST_BLOCK`], and on a 64-bit target has its top eight bits
/// clear, which no user-space address sets. Because a key is odd, a plain
/// 16-aligned pointer written over a freed block decodes to an odd one, so
/// that write is caught every time.
#[inline]
fn next_is_sound(next: usize, len: u32) -> bool {
    if next == 0 {
        return len == 1;
    }
    let high_clear = if cfg!(target_pointer_width = "64") {
        next >> (usize::BITS - 8) == 0
    } else {
        true
    };
    len > 1 && next.is_multiple_of(MAX_ALIGN) && next >= LOWEST_BLOCK && high_clear
}

/// What a failed check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Corruption {
    /// A freed block's next pointer failed [`next_is_sound`].
    Written,
    /// A block was freed while it was its class's head.
    FreedTwice,
}

/// Writes the stop line for `found` in `class` into `line`, and answers its
/// length. It formats into the caller's buffer and allocates nothing.
fn corruption_line(found: Corruption, class: usize, line: &mut [u8; 96]) -> usize {
    let what: &[u8] = match found {
        Corruption::Written => {
            b"heap corruption: a freed block was written after it was freed (pool class "
        }
        Corruption::FreedTwice => b"heap corruption: a block was freed twice (pool class ",
    };
    let mut len = 0;
    let mut put = |bytes: &[u8]| {
        for byte in bytes {
            if let Some(slot) = line.get_mut(len) {
                *slot = *byte;
                len += 1;
            }
        }
    };
    put(what);
    let class = class.min(99);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "each digit is below ten after the `min` above"
    )]
    let digits = [b'0' + (class / 10) as u8, b'0' + (class % 10) as u8];
    put(if class < 10 {
        &digits[1..]
    } else {
        &digits[..]
    });
    put(b")\n");
    len
}

/// Stops the process for corrupted free-list state, as `on_heap_error` does
/// for mimalloc's own checks. One line goes to standard error with one raw
/// write, which takes no lock and allocates nothing.
#[cfg(not(test))]
#[cold]
#[inline(never)]
fn corrupted(found: Corruption, class: usize) {
    let mut line = [0u8; 96];
    let len = corruption_line(found, class, &mut line);
    crate::crash::write_stderr(line.get(..len).unwrap_or(&line));
    std::process::abort();
}

#[cfg(test)]
std::thread_local! {
    /// How many failed checks this thread's caches met. A test build counts
    /// them where a shipped build stops.
    static CAUGHT: Cell<u32> = const { Cell::new(0) };
}

/// Counts corrupted free-list state, where a shipped build stops. The caller
/// then empties the class, or ignores the second free. Neither hands the block
/// to [`Backing`]: it may still be on the list, and freeing it there would be a
/// real double free in the test binary.
#[cfg(test)]
fn corrupted(_: Corruption, _: usize) {
    CAUGHT.with(|caught| caught.set(caught.get() + 1));
}

/// The class that serves `layout`, or `None` when the platform heap does.
///
/// A zero-sized layout never reaches a global allocator, but answering `None`
/// for one keeps the `size - 1` below out of reach of an underflow rather than
/// relying on that.
fn class_of(layout: Layout) -> Option<usize> {
    let size = layout.size();
    if size == 0 || size > MAX_POOLED || layout.align() > MAX_ALIGN {
        return None;
    }
    Some((size - 1) / CLASS_STEP)
}

/// The layout every block of `class` is allocated from [`Backing`] with.
fn block_layout(class: usize) -> Layout {
    let size = (class + 1) * CLASS_STEP;
    debug_assert!(class < CLASS_COUNT && size <= MAX_POOLED);
    #[expect(
        unsafe_code,
        reason = "the size is a non-zero multiple of 16 at most 256 and the \
                  alignment is a power of two, so the checked constructor's \
                  two failure modes cannot arise: each caller's `class` is \
                  an answer of `class_of` or below `CLASS_COUNT`. A panic \
                  raised from inside the allocator would have nowhere to \
                  unwind to"
    )]
    unsafe {
        Layout::from_size_align_unchecked(size, MAX_ALIGN)
    }
}

impl Cache {
    /// Takes a block off `class`'s free list, or null when it is empty.
    ///
    /// It decodes the head block's next pointer and checks it with
    /// [`next_is_sound`] before the list follows it. A pointer that fails
    /// stops the process. A test build counts it, empties the class and
    /// answers null.
    #[inline]
    fn pop(&self, class: usize) -> *mut u8 {
        let entry = &self.classes[class];
        let head = entry.head.get();
        if head.is_null() {
            return head;
        }
        #[expect(
            unsafe_code,
            reason = "every block on this list was pushed by `push` below, whose \
                      contract makes it a block of `block_layout(class)` that \
                      nobody else owns. So it is at least 16 bytes and \
                      16-aligned, and its first word holds the encoded next \
                      pointer written there"
        )]
        let stored = unsafe { ptr::read(head.cast::<usize>()) };
        let next = stored ^ self.key.get() ^ head.addr();
        let len = entry.len.get();
        if !next_is_sound(next, len) {
            corrupted(Corruption::Written, class);
            entry.head.set(ptr::null_mut());
            entry.len.set(0);
            return ptr::null_mut();
        }
        entry.head.set(ptr::with_exposed_provenance_mut(next));
        entry.len.set(len.saturating_sub(1));
        head
    }

    /// Puts `block` on `class`'s free list, or answers `false` when it is full.
    ///
    /// The next pointer is stored as `next ^ key ^ block`. A block that is
    /// already its class's head is being freed twice, which stops the process.
    /// A test build counts it and ignores the second free.
    ///
    /// # Safety
    ///
    /// `block` must be a live allocation [`Backing`] made with
    /// `block_layout(class)` that the caller is giving up ownership of, because
    /// [`Cache::release`] frees it through [`Backing`]. It must be nowhere in
    /// this list already. Only the head is compared with it, so a block that
    /// stands further down would be given to two owners.
    #[expect(
        unsafe_code,
        reason = "the caller's ownership of `block` is what makes writing the next \
                  pointer into its first word sound"
    )]
    #[inline]
    unsafe fn push(&self, class: usize, block: *mut u8) -> bool {
        let entry = &self.classes[class];
        let head = entry.head.get();
        if block == head {
            corrupted(Corruption::FreedTwice, class);
            return true;
        }
        if entry.len.get() >= CLASS_CAPACITY {
            return false;
        }
        let stored = head.expose_provenance() ^ self.key() ^ block.addr();
        #[expect(
            unsafe_code,
            reason = "a block of any class is at least 16 bytes and 16-aligned, \
                      so its first word holds a pointer-sized word"
        )]
        unsafe {
            ptr::write(block.cast::<usize>(), stored);
        }
        entry.head.set(block);
        entry.len.set(entry.len.get() + 1);
        true
    }

    /// Hands every block this cache keeps back to [`Backing`]. Each block is
    /// taken by [`Cache::pop`], so its next pointer is checked as on any pop.
    fn release(&self) {
        for class in 0..CLASS_COUNT {
            loop {
                let block = self.pop(class);
                if block.is_null() {
                    break;
                }
                #[expect(
                    unsafe_code,
                    reason = "every cached block of `class` was allocated with \
                              `block_layout(class)`, which is what `Backing` requires"
                )]
                unsafe {
                    Backing.dealloc(block, block_layout(class));
                }
            }
        }
    }
}

/// How many freed blocks the calling thread's cache holds in the class that
/// serves `layout`, or `0` for a layout no class serves.
///
/// Reads the length `push` and `pop` already keep, so it costs the allocation
/// path nothing. [`crate::budget::pooled_blocks`] is its public face.
pub(crate) fn cached_blocks(layout: Layout) -> u32 {
    class_of(layout).map_or(0, |class| {
        crate::budget::with_cache(|cache| {
            let entry = &cache.classes[class];
            // A shut class has no head and a full length ([`shut_cache`]).
            if entry.head.get().is_null() {
                0
            } else {
                entry.len.get()
            }
        })
    })
}

/// Hands every block the calling thread's cache keeps back to [`Backing`], and
/// keeps the cache shut for the rest of the thread: each class's length is set
/// to [`CLASS_CAPACITY`] with no block on its list, so `push` hands every later
/// free to [`Backing`] and `pop` finds nothing.
///
/// A thread calls it as its body ends, through
/// [`crate::budget::run_then_release_pooled_blocks`]. The frees after that
/// point are the thread's own end: its closure's captures, its result and the
/// standard library's handle. Cached, they stayed allocated for the process.
/// Measured on Windows with `bun nv serve-mem --copies 16`, each `heap 1` line
/// on the reload endpoint left about seven blocks this way, and a burst left
/// about 1100, each pinning a 64 KiB page of its own. It costs the shut thread's
/// last frees a call to [`Backing`], and the allocation path nothing.
pub(crate) fn shut_cache() {
    release_cache();
    crate::budget::with_cache(|cache| {
        for class in &cache.classes {
            class.len.set(CLASS_CAPACITY);
        }
    });
}

/// Hands every block the calling thread's cache keeps back to [`Backing`].
///
/// A thread that is about to end calls it, through
/// [`crate::budget::release_pooled_blocks`]. Without it the blocks of a thread
/// that ended stay allocated and no other thread can use them, because the
/// cache holds no `Drop` type (the module doc's *The one trap*).
pub(crate) fn release_cache() {
    crate::budget::with_cache(Cache::release);
}

// What every `unsafe` block of the two impls below rests on, stated once:
//
// * `class_of(layout)` depends on the layout alone. The caller passes `dealloc`
//   and `realloc` the layout the block was allocated with, so both choose the
//   same way as the allocation did.
// * A block whose layout has a class was taken from `Backing` with
//   `block_layout(class)`, by `alloc`, `alloc_zeroed` or the copy in `realloc`,
//   on this thread or on another one. A cached block keeps that layout. A
//   resize inside one class returns the same block, and its new layout has the
//   same class.
// * A block whose layout has no class was taken from `Backing` with that layout,
//   or resized by `Backing::realloc` to it.

/// [`Backing`], with the calling thread's size-class cache in front of it.
///
/// Each method looks the thread's [`Cache`] up once and runs the cache's own
/// method on it. The registered allocator, `budget::Accounting`, takes the
/// cache from the same lookup as its counters and does not come through here,
/// so only a test build has this: `counting_alloc` and this module's tests.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Pooled;

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "a global allocator's contract is inherently unsafe to implement; \
              every method below forwards to the calling thread's `Cache` \
              unchanged"
)]
unsafe impl GlobalAlloc for Pooled {
    #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        crate::budget::with_cache(|cache| unsafe { cache.alloc(layout) })
    }

    #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        crate::budget::with_cache(|cache| unsafe { cache.dealloc(ptr, layout) });
    }

    #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        crate::budget::with_cache(|cache| unsafe { cache.alloc_zeroed(layout) })
    }

    #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        crate::budget::with_cache(|cache| unsafe { cache.realloc(ptr, layout, new_size) })
    }
}

#[expect(
    unsafe_code,
    reason = "a global allocator's contract is inherently unsafe to implement; \
              every method below either forwards to `Backing` unchanged or \
              serves the request with a block that was taken from `Backing` \
              with the layout of the request's own class"
)]
unsafe impl GlobalAlloc for Cache {
    #[expect(
        unsafe_code,
        reason = "the caller's `layout` obligations are forwarded to `Backing` \
                  verbatim, or met by a cached block of `layout`'s own class"
    )]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(class) = class_of(layout) else {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            return unsafe { Backing.alloc(layout) };
        };
        let cached = self.pop(class);
        if !cached.is_null() {
            return cached;
        }
        #[expect(
            unsafe_code,
            reason = "the class layout is at least as large and as aligned as \
                      the caller's, and is the layout `dealloc` will hand back"
        )]
        unsafe {
            Backing.alloc(block_layout(class))
        }
    }

    #[expect(
        unsafe_code,
        reason = "the caller gives up `ptr` and passes the layout it was \
                  allocated with. So it is a block taken from `Backing` with \
                  `layout`'s class layout, on any thread, or a `Backing` \
                  allocation of `layout` itself"
    )]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(class) = class_of(layout) else {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            unsafe {
                Backing.dealloc(ptr, layout);
            }
            return;
        };
        #[expect(
            unsafe_code,
            reason = "the caller has given up `ptr`, and a block whose layout \
                      has this class was taken from `Backing` with \
                      `block_layout(class)`"
        )]
        let cached = unsafe { self.push(class, ptr) };
        if !cached {
            #[expect(
                unsafe_code,
                reason = "the class layout is the one this block was allocated \
                          with, which is what `Backing` requires"
            )]
            unsafe {
                Backing.dealloc(ptr, block_layout(class));
            }
        }
    }

    #[expect(
        unsafe_code,
        reason = "a cached block carries whatever the last owner left in it, so \
                  the zeroing below is not optional; the uncached path forwards \
                  the caller's contract verbatim"
    )]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let Some(class) = class_of(layout) else {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            return unsafe { Backing.alloc_zeroed(layout) };
        };
        let cached = self.pop(class);
        if !cached.is_null() {
            #[expect(
                unsafe_code,
                reason = "the block is at least `layout.size()` bytes, being of \
                          `layout`'s own class"
            )]
            unsafe {
                ptr::write_bytes(cached, 0, layout.size());
            }
            return cached;
        }
        #[expect(
            unsafe_code,
            reason = "the class layout is at least as large and as aligned as \
                      the caller's, and is the layout `dealloc` will hand back"
        )]
        unsafe {
            Backing.alloc_zeroed(block_layout(class))
        }
    }

    #[expect(
        unsafe_code,
        reason = "`Backing::realloc` may only be handed a pointer that has the \
                  layout passed, which is true when `layout` has no class. It \
                  gives a block of the new layout, so that one may have no \
                  class either. Every other case keeps the block, or goes \
                  through this allocator's own `alloc` and `dealloc`. The \
                  caller of `realloc` gives a `new_size` above zero, as \
                  `alloc` and `Backing::realloc` need"
    )]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let Ok(fresh_layout) = Layout::from_size_align(new_size, layout.align()) else {
            return ptr::null_mut();
        };
        let old = class_of(layout);
        let new = class_of(fresh_layout);
        if old.is_none() && new.is_none() {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            return unsafe { Backing.realloc(ptr, layout, new_size) };
        }
        if old.is_some() && old == new {
            // The block already spans the whole class, so a resize inside one
            // is the identity — and this is the case `$s .= $piece` hits.
            return ptr;
        }
        #[expect(
            unsafe_code,
            reason = "the grow-and-copy fallback `GlobalAlloc` documents, with \
                      both halves going through this allocator. `fresh_layout` \
                      has the caller's `new_size`, which is above zero"
        )]
        let fresh = unsafe { self.alloc(fresh_layout) };
        if !fresh.is_null() {
            #[expect(
                unsafe_code,
                reason = "both blocks are live and distinct, and each is at \
                          least the copied length. The caller gives up `ptr`, \
                          which has `layout`, once the copy exists"
            )]
            unsafe {
                ptr::copy_nonoverlapping(ptr, fresh, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many blocks `class` is currently caching.
    fn cached(class: usize) -> u32 {
        crate::budget::with_cache(|cache| cache.classes[class].len.get())
    }

    /// Allocates and immediately frees one block, answering its address — two
    /// round trips of one class answer the same address iff the cache served
    /// the second.
    fn round_trip(layout: Layout) -> *mut u8 {
        #[expect(unsafe_code, reason = "the layout is non-zero-sized")]
        let block = unsafe { Pooled.alloc(layout) };
        #[expect(unsafe_code, reason = "the block was just allocated with it")]
        unsafe {
            Pooled.dealloc(block, layout);
        }
        block
    }

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).expect("a valid test layout")
    }

    /// The best of five timed runs of `rounds` calls of `step`, in
    /// nanoseconds per call.
    fn best_ns(rounds: u32, step: &dyn Fn()) -> f64 {
        (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                for _ in 0..rounds {
                    step();
                }
                start.elapsed().as_secs_f64() * 1e9 / f64::from(rounds)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// A timing probe, not a guard: it prints to standard error the counted round trip the
    /// registered allocator makes next to the platform heap's, and asserts
    /// nothing. The goal that merged the cache's and the counters' thread
    /// locals ran it before and after, to catch a merge that got slower.
    /// Run it in a release build, by name, with `--ignored -- --nocapture`.
    #[test]
    #[ignore = "a timing probe: run it by name in a release build"]
    #[expect(
        clippy::print_stderr,
        reason = "a probe's figures are its output, and stdout is the language server's"
    )]
    fn the_counted_round_trip_is_timed_beside_the_platform_heap() {
        const ROUNDS: u32 = 2_000_000;
        let small = layout(48);
        let counted = best_ns(ROUNDS, &|| {
            #[expect(unsafe_code, reason = "freed on the next line, with its layout")]
            unsafe {
                let block = crate::budget::Accounting.alloc(std::hint::black_box(small));
                crate::budget::Accounting.dealloc(std::hint::black_box(block), small);
            }
        });
        let grown = best_ns(ROUNDS, &|| {
            #[expect(
                unsafe_code,
                reason = "grown across classes, then freed with the grown layout"
            )]
            unsafe {
                let block = crate::budget::Accounting.alloc(std::hint::black_box(layout(16)));
                let block = crate::budget::Accounting.realloc(block, layout(16), 200);
                crate::budget::Accounting.dealloc(std::hint::black_box(block), layout(200));
            }
        });
        let platform = best_ns(ROUNDS, &|| {
            #[expect(unsafe_code, reason = "freed on the next line, with its layout")]
            unsafe {
                let block = std::alloc::System.alloc(std::hint::black_box(small));
                std::alloc::System.dealloc(std::hint::black_box(block), small);
            }
        });
        let backing = best_ns(ROUNDS, &|| {
            #[expect(unsafe_code, reason = "freed on the next line, with its layout")]
            unsafe {
                let block = Backing.alloc(std::hint::black_box(small));
                Backing.dealloc(std::hint::black_box(block), small);
            }
        });
        eprintln!(
            "counted round trip {counted:.2} ns, counted grow {grown:.2} ns, \
             platform round trip {platform:.2} ns, backing round trip {backing:.2} ns, \
             ratio {:.2}",
            counted / platform
        );
    }

    #[test]
    fn a_released_cache_keeps_no_block() {
        let _ = round_trip(layout(48));
        let class = class_of(layout(48)).expect("48 bytes is pooled");
        assert!(cached(class) > 0, "the freed block was not cached");
        release_cache();
        assert!(
            (0..CLASS_COUNT).all(|class| cached(class) == 0),
            "a class kept a block after the cache was released"
        );
    }

    #[test]
    fn a_freed_block_serves_the_next_request_of_its_class() {
        let first = round_trip(layout(32));
        let second = round_trip(layout(32));
        assert_eq!(first, second, "the class's free list was not consulted");
        crate::budget::release_pooled_blocks();
    }

    #[test]
    fn a_class_is_chosen_by_size_and_alignment() {
        assert_eq!(class_of(layout(1)), Some(0));
        assert_eq!(class_of(layout(16)), Some(0));
        assert_eq!(class_of(layout(17)), Some(1));
        assert_eq!(class_of(layout(MAX_POOLED)), Some(CLASS_COUNT - 1));
        assert_eq!(class_of(layout(MAX_POOLED + 1)), None);
        assert_eq!(class_of(layout(0)), None);
        let over_aligned = Layout::from_size_align(32, MAX_ALIGN * 2).expect("a valid layout");
        assert_eq!(class_of(over_aligned), None);
    }

    #[test]
    fn a_full_class_hands_the_rest_back() {
        // The last class is the largest, and nothing else in this test binary
        // allocates `MAX_POOLED` bytes often enough to move the count under us.
        const CLASS: usize = CLASS_COUNT - 1;
        let held: Vec<*mut u8> = (0..CLASS_CAPACITY + 8)
            .map(|_| {
                #[expect(unsafe_code, reason = "freed in the loop below")]
                unsafe {
                    Pooled.alloc(layout(MAX_POOLED))
                }
            })
            .collect();
        for block in held {
            #[expect(unsafe_code, reason = "allocated with this layout above")]
            unsafe {
                Pooled.dealloc(block, layout(MAX_POOLED));
            }
        }
        assert_eq!(
            cached(CLASS),
            CLASS_CAPACITY,
            "the cache grew past its cap, so it is not O(in-flight)"
        );
        crate::budget::release_pooled_blocks();
    }

    #[test]
    fn a_resize_inside_one_class_keeps_the_block() {
        #[expect(unsafe_code, reason = "freed at the end of the test")]
        let block = unsafe { Pooled.alloc(layout(20)) };
        #[expect(
            unsafe_code,
            reason = "the block is live and was allocated with `layout(20)`"
        )]
        let grown = unsafe { Pooled.realloc(block, layout(20), 30) };
        assert_eq!(block, grown, "a resize inside class 1 reallocated");
        #[expect(unsafe_code, reason = "the block now carries the 30-byte layout")]
        unsafe {
            Pooled.dealloc(grown, layout(30));
        }
        crate::budget::release_pooled_blocks();
    }

    #[test]
    fn a_resize_across_classes_copies() {
        #[expect(unsafe_code, reason = "freed at the end of the test")]
        let block = unsafe { Pooled.alloc_zeroed(layout(16)) };
        #[expect(unsafe_code, reason = "the block is live and 16 bytes")]
        unsafe {
            ptr::write_bytes(block, 0xAB, 16);
        }
        #[expect(
            unsafe_code,
            reason = "the block is live and was allocated with `layout(16)`"
        )]
        let grown = unsafe { Pooled.realloc(block, layout(16), 200) };
        assert!(!grown.is_null());
        #[expect(unsafe_code, reason = "the copy covers the first 16 bytes")]
        let kept = unsafe { ptr::read(grown) };
        assert_eq!(kept, 0xAB, "the grow-and-copy fallback lost the contents");
        #[expect(unsafe_code, reason = "the block now carries the 200-byte layout")]
        unsafe {
            Pooled.dealloc(grown, layout(200));
        }
        crate::budget::release_pooled_blocks();
    }

    #[test]
    fn a_cached_block_is_handed_back_zeroed() {
        #[expect(unsafe_code, reason = "freed on the next line")]
        let dirty = unsafe { Pooled.alloc(layout(48)) };
        #[expect(unsafe_code, reason = "the block is live and 48 bytes")]
        unsafe {
            ptr::write_bytes(dirty, 0xFF, 48);
            Pooled.dealloc(dirty, layout(48));
        }
        #[expect(unsafe_code, reason = "freed at the end of the test")]
        let fresh = unsafe { Pooled.alloc_zeroed(layout(48)) };
        assert_eq!(fresh, dirty, "the free list was not consulted");
        #[expect(unsafe_code, reason = "the block is live and 48 bytes")]
        let bytes = unsafe { std::slice::from_raw_parts(fresh, 48) };
        assert!(
            bytes.iter().all(|byte| *byte == 0),
            "a recycled block reached `alloc_zeroed`'s caller unzeroed"
        );
        #[expect(unsafe_code, reason = "allocated with this layout above")]
        unsafe {
            Pooled.dealloc(fresh, layout(48));
        }
        crate::budget::release_pooled_blocks();
    }

    /// The class the free-list tests use, on a cache of their own, so no
    /// other allocation of the test thread moves its list.
    const CHECKED: usize = 2;

    /// How many failed checks this thread has met so far.
    fn caught() -> u32 {
        CAUGHT.with(Cell::get)
    }

    /// `count` blocks of [`CHECKED`], freed into `cache` in order, so the
    /// last one is the head.
    fn freed_blocks(cache: &Cache, count: usize) -> Vec<*mut u8> {
        let blocks: Vec<*mut u8> = (0..count)
            .map(|_| {
                #[expect(unsafe_code, reason = "the class layout is non-zero-sized")]
                unsafe {
                    Backing.alloc(block_layout(CHECKED))
                }
            })
            .collect();
        for block in &blocks {
            #[expect(unsafe_code, reason = "the block was allocated with the class layout")]
            let kept = unsafe { cache.push(CHECKED, *block) };
            assert!(kept, "an empty class did not keep a block");
        }
        blocks
    }

    /// Hands `blocks` back to [`Backing`] after a check emptied their class.
    fn give_back(blocks: &[*mut u8]) {
        for block in blocks {
            #[expect(unsafe_code, reason = "each block was allocated with the class layout")]
            unsafe {
                Backing.dealloc(*block, block_layout(CHECKED));
            }
        }
    }

    /// Writes `word` over the first word of a freed `block`, as a write after
    /// free would.
    fn overwrite(block: *mut u8, word: usize) {
        #[expect(unsafe_code, reason = "the block is live and 48 bytes")]
        unsafe {
            ptr::write(block.cast::<usize>(), word);
        }
    }

    #[test]
    fn a_written_next_pointer_in_a_freed_block_is_caught() {
        let cache = Cache::new();
        let blocks = freed_blocks(&cache, 2);
        let before = caught();
        // A plain pointer to a live block, the most plausible thing to forge.
        overwrite(blocks[1], blocks[0].addr());
        assert!(
            cache.pop(CHECKED).is_null(),
            "a forged next pointer was followed"
        );
        assert_eq!(caught(), before + 1, "the write was not caught");
        assert_eq!(
            cache.classes[CHECKED].len.get(),
            0,
            "the class was not emptied"
        );
        give_back(&blocks);
    }

    #[test]
    fn a_null_next_pointer_before_the_last_block_is_caught() {
        let cache = Cache::new();
        let blocks = freed_blocks(&cache, 2);
        let before = caught();
        // The encoding of null: it decodes cleanly, but one block remains.
        overwrite(blocks[1], cache.key.get() ^ blocks[1].addr());
        assert!(cache.pop(CHECKED).is_null(), "a cut list was followed");
        assert_eq!(caught(), before + 1, "the cut list was not caught");
        give_back(&blocks);
    }

    #[test]
    fn a_small_block_freed_twice_in_a_row_is_refused() {
        let cache = Cache::new();
        let blocks = freed_blocks(&cache, 1);
        let before = caught();
        #[expect(unsafe_code, reason = "the second free the check exists for")]
        let kept = unsafe { cache.push(CHECKED, blocks[0]) };
        assert!(kept, "the second free reached the heap");
        assert_eq!(caught(), before + 1, "the second free was not caught");
        assert_eq!(
            cache.classes[CHECKED].len.get(),
            1,
            "the list took the block twice"
        );
        let mut line = [0u8; 96];
        let len = corruption_line(Corruption::FreedTwice, CHECKED, &mut line);
        assert_eq!(
            &line[..len],
            b"heap corruption: a block was freed twice (pool class 2)\n"
        );
        assert_eq!(cache.pop(CHECKED), blocks[0]);
        give_back(&blocks);
    }

    #[test]
    fn a_next_pointer_is_stored_encoded_with_the_threads_key() {
        let cache = Cache::new();
        let blocks = freed_blocks(&cache, 2);
        let key = cache.key.get();
        assert_eq!(key & 1, 1, "a seeded key is odd");
        #[expect(unsafe_code, reason = "the block is live and 48 bytes")]
        let stored = unsafe { ptr::read(blocks[1].cast::<usize>()) };
        assert_ne!(
            stored,
            blocks[0].addr(),
            "the next pointer was stored plain"
        );
        assert_eq!(stored, blocks[0].addr() ^ key ^ blocks[1].addr());
        #[expect(unsafe_code, reason = "the block is live and 48 bytes")]
        let last = unsafe { ptr::read(blocks[0].cast::<usize>()) };
        assert_eq!(
            last,
            key ^ blocks[0].addr(),
            "the last block's null was stored plain"
        );
        assert_eq!(cache.pop(CHECKED), blocks[1]);
        assert_eq!(cache.pop(CHECKED), blocks[0]);
        give_back(&blocks);
    }

    #[test]
    fn release_cache_checks_every_block_it_hands_back() {
        let cache = Cache::new();
        let blocks = freed_blocks(&cache, 3);
        let before = caught();
        // The middle block: the release hands the head back, then reads this.
        overwrite(blocks[1], 0);
        cache.release();
        assert_eq!(caught(), before + 1, "the release followed a written block");
        give_back(&blocks[..2]);
    }
}
