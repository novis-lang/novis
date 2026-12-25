//! The decompression bound: Novis's patch, absent from the published crate.
//!
//! A caller [`set`]s a ceiling and a ratio on its thread before it opens or reads a document, and
//! [`take`]s the result after. While one is set, every stream filter that decompresses stops once
//! its output passes `min(input × ratio, ceiling)`, as the output grows, and fails as a broken
//! stream does. The first such stop is recorded, so the caller can tell a bomb from a stream
//! that was only broken. Without `std` no bound is ever set.
//!
//! That bounds one decode. A page decodes a form again each time it draws it, so forms that each
//! draw the next one twice double the work at every level. [`start_page`] therefore also gives the
//! decodes that follow one shared allowance of `ceiling` bytes. Each decode takes its input, its
//! output and [`STREAM`] bytes from it, and none starts once it is used up.
//!
//! A table a font states as ranges, such as the widths of its characters, grows the same way from a
//! few bytes. [`expanded`] takes its entries from the same allowance.
//!
//! A result the document keeps, such as a decoded object stream, is made once and read often. It is
//! made in [`apart`], outside a page's allowance, and what stopped it is kept beside it and
//! recorded again with [`replay`] at each read. So a second read of a page ends like the first.

/// Which half of the bound stopped a decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breach {
    /// The output passed the ceiling.
    Ceiling,
    /// The output passed the ratio times its input.
    Ratio,
    /// The decodes of one page together passed the ceiling.
    Page,
}

/// What each decode takes from a page's allowance besides its bytes: about the work of finding the
/// stream and starting to interpret it.
const STREAM: u64 = 1024;

#[cfg(feature = "std")]
std::thread_local! {
    static BOUND: core::cell::Cell<Option<(u64, u64)>> = const { core::cell::Cell::new(None) };
    static BREACH: core::cell::Cell<Option<Breach>> = const { core::cell::Cell::new(None) };
    /// What is left of the page's allowance, where one is set.
    static LEFT: core::cell::Cell<Option<u64>> = const { core::cell::Cell::new(None) };
}

/// Bounds every decode on this thread to at most `ceiling` bytes and `ratio` bytes per byte of
/// input, until [`take`].
#[cfg(feature = "std")]
pub fn set(ceiling: u64, ratio: u64) {
    BOUND.set(Some((ceiling, ratio)));
    BREACH.set(None);
    LEFT.set(None);
}

/// Gives the decodes from here to the next call, or to [`take`], one new allowance.
#[cfg(feature = "std")]
pub fn start_page() {
    LEFT.set(BOUND.get().map(|(ceiling, _)| ceiling));
}

/// Removes this thread's bound, and returns the first breach since [`set`].
#[cfg(feature = "std")]
pub fn take() -> Option<Breach> {
    BOUND.set(None);
    LEFT.set(None);
    BREACH.take()
}

/// `make`'s result and the first breach in it, which is not recorded. Its decodes take nothing
/// from the page's allowance. Where `shared`, they have one of their own.
pub(crate) fn apart<T>(shared: bool, make: impl FnOnce() -> T) -> (T, Option<Breach>) {
    #[cfg(feature = "std")]
    {
        let (left, breach) = (LEFT.take(), BREACH.take());
        if shared {
            start_page();
        }
        let made = make();
        LEFT.set(left);
        (made, BREACH.replace(breach))
    }
    #[cfg(not(feature = "std"))]
    {
        let _ = shared;
        (make(), None)
    }
}

/// Records the breach [`apart`] returned, unless one is recorded already.
pub(crate) fn replay(breach: Option<Breach>) {
    #[cfg(feature = "std")]
    if BREACH.get().is_none() {
        BREACH.set(breach);
    }
    let _ = breach;
}

/// Takes the start of a decode of `input` bytes from the page's allowance. `false` where that is
/// more than is left.
pub(crate) fn start(input: usize) -> bool {
    take_left(STREAM.saturating_add(input as u64))
}

/// Takes the `output` bytes a decode produced from the page's allowance, also where the decode
/// then failed. `false` where that is more than is left.
pub(crate) fn produced(output: usize) -> bool {
    take_left(output as u64)
}

/// Takes the `bytes` of a table written out from ranges in the file from the page's allowance.
/// `false` where that is more than is left.
pub fn expanded(bytes: u64) -> bool {
    take_left(bytes)
}

fn take_left(bytes: u64) -> bool {
    #[cfg(feature = "std")]
    if let Some(left) = LEFT.get() {
        let rest = left.checked_sub(bytes);
        LEFT.set(Some(rest.unwrap_or(0)));
        if rest.is_none() {
            replay(Some(Breach::Page));
            return false;
        }
    }
    let _ = bytes;
    true
}

/// The most bytes a decode of `input` bytes may produce, and which half gives that number.
pub(crate) fn cap(input: usize) -> (usize, Breach) {
    #[cfg(feature = "std")]
    if let Some((ceiling, ratio)) = BOUND.get() {
        let by_ratio = (input as u64).saturating_mul(ratio);
        let (bytes, half) = if by_ratio < ceiling {
            (by_ratio, Breach::Ratio)
        } else {
            (ceiling, Breach::Ceiling)
        };
        return (usize::try_from(bytes).unwrap_or(usize::MAX), half);
    }
    let _ = input;
    (usize::MAX, Breach::Ceiling)
}

/// Whether a decode passed the bound since [`set`].
pub(crate) fn breached() -> bool {
    #[cfg(feature = "std")]
    return BREACH.get().is_some();
    #[cfg(not(feature = "std"))]
    false
}

/// Whether `output` bytes from a decode of `input` bytes pass the bound. The first that does is
/// recorded for [`take`].
pub(crate) fn passed(output: usize, input: usize) -> bool {
    let (bytes, half) = cap(input);
    if output <= bytes {
        return false;
    }
    #[cfg(feature = "std")]
    if BREACH.get().is_none() {
        BREACH.set(Some(half));
    }
    let _ = half;
    true
}
