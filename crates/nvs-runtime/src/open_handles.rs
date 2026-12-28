//! A count of what this process has open, for the tests of the files that call the system: the
//! descriptors on Unix and the handles on Windows.
//!
//! Tests of one binary may run side by side and open files of their own, so one exact comparison
//! would fail at random. [`assert_none_left_open`] repeats the call instead: a call that leaves one
//! thing open grows the count by [`REPEATS`], which is more than the [`ALLOWED`] that other tests
//! may open meanwhile. A test that opens more than that at once holds [`opening_many`], so it never
//! runs during a count.

use parking_lot::{Mutex, MutexGuard};

/// Held during a count, and by a test that opens many files.
static COUNTING: Mutex<()> = Mutex::new(());

/// Keeps every count of this process waiting until the guard is dropped, for a test that opens
/// [`ALLOWED`] files or more at once. The test takes it before it opens the first one.
pub(crate) fn opening_many() -> MutexGuard<'static, ()> {
    COUNTING.lock()
}

/// How often [`assert_none_left_open`] repeats the call.
const REPEATS: usize = 500;

/// The growth of the count that other tests may cause.
const ALLOWED: usize = 250;

/// Runs `once` many times, and fails where the process has more open afterwards than before.
///
/// Where the system allows fewer open files than [`REPEATS`], a leak fails inside `once`.
#[track_caller]
pub(crate) fn assert_none_left_open(mut once: impl FnMut()) {
    let _counting = COUNTING.lock();
    // The first run opens what the process keeps, such as the system's random source.
    once();
    let before = count();
    for _ in 0..REPEATS {
        once();
    }
    let after = count();
    assert!(
        after < before + ALLOWED,
        "{REPEATS} runs raised the count of open handles from {before} to {after}"
    );
}

/// The descriptors this process has open.
#[cfg(unix)]
fn count() -> usize {
    std::fs::read_dir("/dev/fd")
        .expect("the system lists the open descriptors")
        .count()
}

/// The handles this process has open.
#[cfg(windows)]
fn count() -> usize {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    let mut open = 0_u32;
    #[expect(
        unsafe_code,
        reason = "`std` has no count of the open handles. The process handle is the constant that \
                  names this process, and the out-parameter is a `u32` on this stack"
    )]
    // SAFETY: the call writes one `u32` through a pointer that is valid for it.
    let read = unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut open) };
    assert_ne!(read, 0, "the system counts the open handles");
    usize::try_from(open).expect("a `u32` fits")
}
