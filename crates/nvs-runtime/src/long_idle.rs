//! The process-lifetime caches the long idle empties
//! (`rule:programs/memory-comes-back-to-its-baseline` § *The caches*).
//!
//! A few caches live for the process and grow with names the configuration gives: a parsed CA
//! bundle per path, a DKIM key per key file, an OAuth token per mail block, the queue counts per
//! connection. A reload that names a new path or block adds an entry, and nothing removed the old
//! one. Each such cache registers a function that empties it, once, when it first stores an entry
//! ([`register`]). A process calls [`free_caches`] at its long idle: `nvs serve`'s compile check
//! once no compile ran for the long idle, and `nvs lsp` once no request came for it. The next use
//! of each name reads it again.
//!
//! The caches live in crates this one cannot reach, which is why each one registers itself.
//!
//! **What it costs:** one slot per cache kind, a constant. The next use of a freed entry after a
//! long idle parses its file again, or fetches its token again, which is once per quiet spell.

use std::sync::OnceLock;

/// A function that empties one cache.
pub type Free = fn();

/// The registered caches. A constant bound: one slot per cache kind that registers.
static FREES: [OnceLock<Free>; 8] = [const { OnceLock::new() }; 8];

/// Adds `free` to what [`free_caches`] runs. Each cache calls it once, through a
/// [`std::sync::Once`] of its own, when it first stores an entry.
///
/// # Panics
///
/// When more caches register than [`FREES`] has slots, which is a change to Novis itself.
pub fn register(free: Free) {
    let added = FREES.iter().any(|slot| slot.set(free).is_ok());
    assert!(added, "every process cache has a slot");
}

/// Empties every registered cache. A process calls it at its long idle. A value a request still
/// holds stays alive until that request lets it go: each cache hands out shared copies.
pub fn free_caches() {
    for free in FREES.iter().filter_map(OnceLock::get) {
        free();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static FREED: AtomicU32 = AtomicU32::new(0);
    static KEPT: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn free() {
        FREED.fetch_add(1, Ordering::Relaxed);
        drop(std::mem::take(&mut *KEPT.lock().expect("not poisoned")));
    }

    /// A registered cache is empty after the long idle, and a cache registers once.
    #[test]
    fn the_long_idle_empties_every_registered_cache() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        for name in ["a", "b"] {
            KEPT.lock().expect("not poisoned").push(name.to_owned());
            ONCE.call_once(|| super::register(free));
        }
        super::free_caches();
        assert!(KEPT.lock().expect("not poisoned").is_empty());
        assert!(FREED.load(Ordering::Relaxed) >= 1);
    }
}
