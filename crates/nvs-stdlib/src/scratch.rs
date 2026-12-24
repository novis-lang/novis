//! The one buffer a thread reads into, for a read whose length is known only after it.
//!
//! `Core\Net` and `Core\Process` read what has arrived, up to a ceiling far above a usual answer.
//! Each read goes into this buffer, and only the bytes it wrote are copied out.
//!
//! **The buffer is the thread's, never a request's.** It outlives the request whose read made it, so
//! it is allocated and freed under [`Detached`], and a request is charged for its answer alone.
//!
//! **What it spends:** one buffer per thread that reads, as long as the longest read it served: at
//! most 256 KiB, `Core\Net`'s ceiling. It lives as long as the thread. In return a read neither
//! allocates nor zeroes a buffer.

use std::cell::Cell;

use nvs_runtime::budget::Detached;

thread_local! {
    /// This thread's buffer, empty until its first read. See [`with_scratch`].
    static SCRATCH: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
}

/// The buffer while a read uses it. Its drop puts it back, on a return and on an unwind.
struct Taken(Vec<u8>);

impl Drop for Taken {
    fn drop(&mut self) {
        let _process = Detached::begin();
        drop(SCRATCH.replace(std::mem::take(&mut self.0)));
    }
}

/// Runs `read` over the first `len` bytes of this thread's buffer, and returns what it returns.
///
/// **`read` must not park its task.** Another task of this thread would then find no buffer and make
/// a second one. A socket's read therefore takes the buffer inside each attempt
/// ([`nvs_host::net::NvsStream::read_by`]), which never waits.
///
/// The buffer is not zeroed between reads, so `read` copies out only the bytes it wrote.
pub(crate) fn with_scratch<T>(len: usize, read: impl FnOnce(&mut [u8]) -> T) -> T {
    let mut taken = Taken(SCRATCH.take());
    if taken.0.len() < len {
        let _process = Detached::begin();
        taken.0.resize(len, 0);
    }
    read(&mut taken.0[..len])
}

#[cfg(test)]
mod tests {
    use super::with_scratch;
    use nvs_runtime::budget::live_bytes;

    /// The first read on a thread makes the buffer and a longer one makes it grow. Neither is
    /// charged to the request that reads, also when the read panics.
    #[test]
    fn the_buffer_is_charged_to_no_request() {
        let before = live_bytes();
        with_scratch(1024, |buffer| buffer.fill(1));
        assert_eq!(live_bytes(), before, "the read that makes the buffer");
        with_scratch(64 * 1024, |buffer| buffer.fill(2));
        assert_eq!(live_bytes(), before, "the read that makes it grow");

        let ended = std::panic::catch_unwind(|| with_scratch(8, |_| panic!("the read failed")));
        drop(ended);
        let kept = with_scratch(1, |buffer| buffer[0]);
        assert_eq!(kept, 2, "a read that panics gives the buffer back");
    }
}
