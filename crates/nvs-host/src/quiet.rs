//! A core's short idle: once a core has run no turn of work for [`SHORT_IDLE`], it hands its
//! allocator's cached blocks back and gives the pages they leave empty to the system
//! (`rule:programs/memory-comes-back-to-its-baseline`).
//!
//! **A turn of work is a turn of a task whose root is [`nvs_runtime::TaskRoot::Request`]**: a
//! request, a connection, a scheduled fire, a placed child. A [`nvs_runtime::TaskRoot::Worker`]
//! task is no work: the receptionist that drains a core's inbox, and a queue worker polling its
//! table. So ringing a core's inbox bell wakes the core without restarting its quiet clock, which
//! is how [`crate::worker::skip_idle`] makes every core read a moved clock. A request task that
//! only wakes on a timer to look for work, the schedule ticker, is no work either
//! ([`crate::Scheduler::spawn_polling`]). The fires it spawns are work.
//!
//! The scheduler counts the turns of work with one add on [`Quiet`], and reads no clock for them.
//! The clock is read only when the core is about to wait with nothing ready
//! ([`crate::Scheduler::idle_wait`]), on [`nvs_runtime::budget::idle_clock`], so a test reaches the
//! short idle by moving that clock. The short idle is one more bound on the wait the reactor
//! already makes, beside the idle trim of the task stacks.
//!
//! A core rests once and not again until a turn of work: an idle core wakes once for the short
//! idle, and then waits for its next work with no deadline of its own.
//!
//! **A rest frees the constant sets no loaded unit holds.** A core keeps one set of constant
//! arrays per program version ([`nvs_runtime::ConstantArrays`]). Once a version is unloaded,
//! its set stayed on each core until that core loaded another version. The rest drops it first,
//! through [`nvs_runtime::ConstantArrays::free_unheld`], so the blocks it leaves are handed back
//! in the same rest. A set a loaded unit or a running context still holds stays.
//!
//! **A resting core collects again when another thread freed its memory.** Under mimalloc a
//! block belongs to the heap of the thread that allocated it, and a block another thread frees
//! goes back to that heap only when its owner collects. A request's core compiles a program
//! nobody used, so the program's tables and its kept front end are on that core's heap. The
//! compile check frees them at the long idle, after every core rested, and their pages stayed
//! with the resting cores: on `bun nv serve-mem --copies 16`, hundreds of megabytes above a live
//! heap of 3 MB. So a thread that frees such memory calls [`collect_everywhere`], which moves
//! [`COLLECTS`] and rings every core, and a resting core that sees it moved collects once more.
//! `nvs serve`'s main thread, which compiled the program at boot, collects too ([`collect_until`]).
//!
//! **The cores collect first, and every other thread after them.** The long idle's unload makes
//! each core drop its last reference to an unloaded unit, and those frees land on the pages of
//! the thread that compiled the unit. A thread that collected before a core dropped its unit kept
//! those pages until the next long idle: on `bun nv serve-mem --copies 16`, some rests read 50
//! to 70 MB above the others with the same live heap. So [`collect_everywhere`] waits, for at most
//! [`CORES_COLLECT_WITHIN`], until every serving core read the new count, and only then wakes the
//! other threads. Its caller collects after it returns.
//!
//! **The other threads collect before the caller does, and the caller collects alone.** mimalloc
//! gives committed pages back in a purge, and only one thread purges at a time: a forced purge
//! that finds another one running is skipped. The main thread, the reload check thread and the
//! watch thread collected at the same moment, so the pages freed after the purging thread's scan
//! stayed committed until a later purge: on `bun nv serve-mem --copies 16`, rests read 20 to 90 MB
//! above the floor with a live heap of 3 MB. So each thread woken here collects through
//! [`collect_here`], which counts it as done, and [`collect_everywhere`] waits for all of them,
//! for at most [`CORES_COLLECT_WITHIN`] more. Its caller's own collect is then the last one, and
//! its purge finds every freed page.
//!
//! **What it costs:** one add per turn of work, four words per scheduler, and one clock read,
//! one atomic load and one atomic store each time the core is about to wait. A rest costs one
//! pass over the core's cached blocks. The blocks it freed are allocated again by the next work.
//! A collect at the long idle costs each core one pass over its heap, and the caller of
//! [`collect_everywhere`] waits until the other threads made theirs.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How many times a thread asked every core to collect ([`collect_everywhere`]).
static COLLECTS: AtomicU64 = AtomicU64::new(0);

/// How long [`collect_everywhere`] waits for the serving cores to read a new count. A core
/// that runs a long turn of work reads it after this bound, and collects then.
pub const CORES_COLLECT_WITHIN: Duration = Duration::from_secs(5);

/// Asks every core to give back the pages that frees on other threads left empty on its heap,
/// and rings each one so a resting core does it now. Once every serving core read the request,
/// or after [`CORES_COLLECT_WITHIN`], it wakes the other threads that collect. A thread calls it
/// after it freed memory that cores allocated, such as the programs the long idle unloads, and
/// collects its own heap after it returns. A core that has not rested yet collects when it rests.
pub fn collect_everywhere() {
    let collects = COLLECTS.fetch_add(1, Ordering::SeqCst) + 1;
    *lock_done() = (collects, 0);
    crate::worker::ring_every_core_and_wait(collects, CORES_COLLECT_WITHIN);
    let mut expected = COLLECTORS.load(Ordering::SeqCst);
    wake_collector();
    {
        let watchers = lock_watchers();
        expected += watchers.len();
        for (_, wake) in watchers.iter() {
            wake();
        }
    }
    wait_for_collects(collects, expected, CORES_COLLECT_WITHIN);
}

/// The [`COLLECTS`] count the threads woken by [`collect_everywhere`] collect for, and how many
/// of them collected since it was set ([`collect_here`]).
static DONE: (Mutex<(u64, usize)>, Condvar) = (Mutex::new((0, 0)), Condvar::new());

fn lock_done() -> std::sync::MutexGuard<'static, (u64, usize)> {
    DONE.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until `expected` threads collected for `collects`, for at most `within`.
fn wait_for_collects(collects: u64, expected: usize, within: Duration) {
    let deadline = Instant::now() + within;
    let mut done = lock_done();
    while done.0 == collects && done.1 < expected {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        done = DONE
            .1
            .wait_timeout(done, deadline - now)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Collects the calling thread's heap, and counts it as one of the collects the last
/// [`collect_everywhere`] waits for. A thread that [`on_collect`] wakes calls it.
pub fn collect_here() {
    // Read before the collect, so the collect comes after the request it counts for.
    let collects = COLLECTS.load(Ordering::SeqCst);
    nvs_runtime::budget::return_freed_memory();
    let mut done = lock_done();
    if done.0 == collects {
        done.1 += 1;
        DONE.1.notify_all();
    }
}

/// A wake a thread outside the cores registered with [`on_collect`].
type Wake = Box<dyn Fn() + Send>;

/// The wakes [`on_collect`] registered, each with the number its [`CollectWatch`] removes.
static WATCHERS: Mutex<Vec<(u64, Wake)>> = Mutex::new(Vec::new());

/// The number the next [`on_collect`] gives its watch.
static NEXT_WATCH: AtomicU64 = AtomicU64::new(0);

fn lock_watchers() -> std::sync::MutexGuard<'static, Vec<(u64, Wake)>> {
    WATCHERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Calls `wake` at each [`collect_everywhere`] until the returned watch is dropped.
///
/// It is for a thread that compiles and then waits on a channel of its own, such as the reload
/// endpoint's check thread: `wake` sends it a message, and the thread collects its heap. `wake`
/// runs on the thread that called [`collect_everywhere`], under a lock, so it only sends. The
/// thread collects with [`collect_here`], which [`collect_everywhere`] waits for.
/// Cost: one entry per such thread, and one call per long idle.
pub fn on_collect(wake: impl Fn() + Send + 'static) -> CollectWatch {
    let id = NEXT_WATCH.fetch_add(1, Ordering::Relaxed);
    lock_watchers().push((id, Box::new(wake)));
    CollectWatch(id)
}

/// Removes its wake from [`on_collect`]'s list when it is dropped.
#[derive(Debug)]
pub struct CollectWatch(u64);

impl Drop for CollectWatch {
    fn drop(&mut self) {
        let removed = {
            let mut watchers = lock_watchers();
            let removed = watchers
                .iter()
                .position(|(id, _)| *id == self.0)
                .map(|at| watchers.swap_remove(at));
            if watchers.is_empty() {
                // An empty list keeps no capacity, so the heap's size does not depend on history.
                *watchers = Vec::new();
            }
            removed
        };
        // The wake is dropped outside the lock.
        drop(removed);
    }
}

/// Wakes the thread in [`collect_until`]. Held while [`COLLECTS`] or the end it waits on is read,
/// so no wake is lost between its check and its wait.
static COLLECTOR: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// How many threads wait in [`collect_until`], so [`collect_everywhere`] knows how many collects
/// to wait for.
static COLLECTORS: AtomicUsize = AtomicUsize::new(0);

fn wake_collector() {
    let _held = COLLECTOR.0.lock().unwrap_or_else(PoisonError::into_inner);
    COLLECTOR.1.notify_all();
}

/// Collects the calling thread's heap each time [`collect_everywhere`] is called, until `ended`
/// is set by [`end_collect`].
///
/// `nvs serve`'s main thread compiles the program at boot and then only waits for the cores to
/// end. The long idle frees that program on another thread, so its pages stay on the main
/// thread's heap until the main thread collects: measured on Linux with `bun nv serve-mem
/// --copies 16`, 672 MB stayed in mimalloc at rest above a live heap of 3 MB. So the main thread
/// waits here, and another thread waits for the cores. Cost: that one thread, blocked.
pub fn collect_until(ended: &AtomicBool) {
    COLLECTORS.fetch_add(1, Ordering::SeqCst);
    let mut seen = COLLECTS.load(Ordering::SeqCst);
    let mut held = COLLECTOR.0.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if ended.load(Ordering::SeqCst) {
            COLLECTORS.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let asked = COLLECTS.load(Ordering::SeqCst);
        if asked != seen {
            seen = asked;
            drop(held);
            collect_here();
            held = COLLECTOR.0.lock().unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        held = COLLECTOR
            .1
            .wait(held)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Sets `ended` and wakes the thread in [`collect_until`], so it returns.
pub fn end_collect(ended: &AtomicBool) {
    ended.store(true, Ordering::SeqCst);
    wake_collector();
}

/// How long a core runs no turn of work before it rests: the short idle of
/// `rule:programs/memory-comes-back-to-its-baseline`.
pub const SHORT_IDLE: Duration = Duration::from_secs(30);

/// How long a process does no work before it drops its whole analysis state and the programs
/// nobody used: the long idle of `rule:programs/memory-comes-back-to-its-baseline`. A core does
/// not wait on it; the compile check of `nvs serve` does.
pub const LONG_IDLE: Duration = Duration::from_secs(600);

/// Taken for its whole run by a test of this crate that moves the process's idle clock, and by
/// one that counts what a waiting core does. A core that waits reads the clock, so a move made
/// by another test can make it rest in the middle of a count.
#[cfg(test)]
pub(crate) static IDLE_CLOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One scheduler's quiet clock: the turns of work it ran, and since when it ran none.
#[derive(Debug, Default)]
pub(crate) struct Quiet {
    /// Turns of work this scheduler ran, counted by [`Quiet::work`].
    turns: u64,
    /// [`Quiet::turns`] as [`Quiet::wait`] last read it.
    seen: u64,
    /// When the core last ran a turn of work, on the idle clock. `None` before the first wait.
    since: Option<Instant>,
    /// Whether the core rested after its last turn of work.
    rested: bool,
    /// [`COLLECTS`] as this core last collected.
    collected: u64,
    /// Whether the core's blocking pool ran a job when the core last rested or
    /// collected, so the core ends the pool at a later wait, once its jobs ended.
    /// The pool's last job pokes the core for that wait
    /// ([`crate::blocking::end_pool_when_idle`]).
    pool: bool,
}

impl Quiet {
    /// Counts one turn of work.
    pub(crate) fn work(&mut self) {
        self.turns = self.turns.wrapping_add(1);
    }

    /// When the core reaches its long idle: [`LONG_IDLE`] after its last turn of work, on the idle
    /// clock, as [`Quiet::wait`] last read it. `None` before the first wait, and `None` where the
    /// time does not fit in an [`Instant`], which is never.
    pub(crate) fn long_idle_at(&self) -> Option<Instant> {
        self.since.and_then(|since| since.checked_add(LONG_IDLE))
    }

    /// Whether the core rested after its last turn of work.
    pub(crate) fn rested(&self) -> bool {
        self.rested
    }

    /// Called when the core is about to wait with nothing ready. Rests once the core ran no turn
    /// of work for [`SHORT_IDLE`], and returns how long the wait may last before the short idle
    /// is due. `None` once the core rested, so the wait is not bounded for it.
    pub(crate) fn wait(&mut self) -> Option<Duration> {
        // Read before the clock, so the clock is at least as far as the skip published below.
        let skipped = crate::worker::skips_begun();
        let now = nvs_runtime::budget::idle_clock();
        if self.since.is_none() || self.turns != self.seen {
            self.seen = self.turns;
            self.since = Some(now);
            self.rested = false;
        }
        let left = if self.rested {
            None
        } else {
            let since = self.since.unwrap_or(now);
            let left = (since + SHORT_IDLE).saturating_duration_since(now);
            if left.is_zero() {
                self.collected = COLLECTS.load(Ordering::SeqCst);
                // First, so the blocks the freed sets leave are handed back below.
                nvs_runtime::ConstantArrays::free_unheld();
                nvs_runtime::budget::release_pooled_blocks();
                self.pool = crate::blocking::collect_idle_threads();
                self.rested = true;
                None
            } else {
                Some(left)
            }
        };
        if self.rested {
            let asked = COLLECTS.load(Ordering::SeqCst);
            if asked != self.collected {
                self.collected = asked;
                nvs_runtime::budget::return_freed_memory();
                self.pool = crate::blocking::collect_idle_threads();
            } else if self.pool {
                self.pool = crate::blocking::end_pool_when_idle();
            }
        }
        // A core that has not rested has collected nothing yet, and collects when it rests.
        let collects = if self.rested {
            self.collected
        } else {
            COLLECTS.load(Ordering::SeqCst)
        };
        crate::worker::publish_quiet(skipped, self.rested, collects);
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_rests_once_after_the_short_idle_and_again_only_after_work() {
        let _clock = IDLE_CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut quiet = Quiet::default();
        let first = quiet
            .wait()
            .expect("a core that never rested waits for the short idle");
        assert!(first <= SHORT_IDLE);
        nvs_runtime::budget::skip_idle_time(SHORT_IDLE);
        assert_eq!(
            quiet.wait(),
            None,
            "the short idle passed, so the core rests"
        );
        assert!(quiet.rested);
        nvs_runtime::budget::skip_idle_time(SHORT_IDLE);
        assert_eq!(quiet.wait(), None);
        quiet.work();
        assert!(
            quiet.wait().is_some(),
            "a turn of work starts the quiet clock again"
        );
        assert!(!quiet.rested);
    }

    #[test]
    fn a_rest_frees_the_constant_sets_no_unit_holds() {
        use std::sync::Arc;

        use nvs_runtime::ConstantArrays;
        use nvs_runtime::object::FieldDefault;

        let _clock = IDLE_CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let recipe = || FieldDefault::Array(vec![("0".to_owned(), FieldDefault::Int(1))]);
        let loaded: Arc<[FieldDefault]> = Arc::from(vec![recipe()]);
        let unloaded: Arc<[FieldDefault]> = Arc::from(vec![recipe()]);
        let kept = std::rc::Rc::downgrade(&ConstantArrays::on_this_core(&loaded));
        let freed = std::rc::Rc::downgrade(&ConstantArrays::on_this_core(&unloaded));
        drop(unloaded);
        assert!(freed.upgrade().is_some(), "the core's table still holds it");
        let mut quiet = Quiet::default();
        let _ = quiet.wait();
        nvs_runtime::budget::skip_idle_time(SHORT_IDLE);
        assert_eq!(quiet.wait(), None, "the core rests");
        assert!(
            freed.upgrade().is_none(),
            "no unit holds it, so the rest frees it"
        );
        assert!(
            kept.upgrade().is_some(),
            "a loaded unit holds it, so it stays"
        );
        drop(loaded);
    }
}
