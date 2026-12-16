//! `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s fair share: a
//! core accepts a new connection only while its own load is at most its share
//! of the process's load.
//!
//! The load of a core is its open connections, over every listener it accepts
//! on, plus the queue jobs running on it. The share is the process's load
//! divided by the live cores, rounded up. The live cores are the cores that
//! took a [`Seat`] less the ones the watchdog reports wedged
//! ([`Admission::wedged_cores`]). A core at its share takes one more connection
//! and then stops, so light sequential traffic stays on the one warm core and a
//! burst spreads.
//!
//! # Why the kernel needs help
//!
//! Every core registers its own handle on each listening socket, so a new
//! connection wakes every parked accept loop and the first core to run takes
//! it. That is usually the core that is already awake, and it then accepts
//! again at once, so one core drained a whole burst. Each core has its own
//! database pool per key, so a burst on one core met that core's `max` while
//! the others held nothing.
//!
//! # The counts
//!
//! One counter per core, aligned to its own cache lines, written only by its
//! own core and read by every core. A core sums the counters before it
//! accepts, so no core writes a line another core writes: O(cores) relaxed
//! loads per accepted connection and no shared read-modify-write. Relaxed is
//! enough because nothing is published through these numbers. A stale sum
//! moves the bound by the connections accepted since, which the next accept
//! reads again.
//!
//! # Waiting while over the share
//!
//! A core over its share parks on its own connections, never on the listener:
//! a connection that ends on the core wakes its accept loops, and the drain
//! still does. Before it parks, a core wakes the parked accept loops of the
//! core with the lowest load that is at most the share, so no connection waits
//! while a live core is under its share. Each parked loop leaves a
//! [`RemoteWake`] in its core's slot, and that list is taken only on this slow
//! path: a core under its share takes no lock.
//!
//! **A wedged core wakes the parked loops.** A core the watchdog reports
//! wedged leaves the live count, so every other core's share grows. A loop
//! parked over its share may then be under it, and with every other core
//! wedged or parked no connection would wake it. So the share follows the
//! watchdog's wedged count, and each change wakes every parked loop once.
//!
//! **Not every core can be over the share at once.** The loads sum to the
//! process's load, and the share is at least that sum over the live cores, so
//! at least one live core is at most its share and accepts. A loop parks only
//! after it has put its wake in its slot and read the share again, so a wake
//! another core sends between the two is not lost.
//!
//! # What it spends
//!
//! Per process: one slot of two cache lines per core, a list of wakes per
//! core that holds one entry per accept loop parked over its share, and one
//! callback the watchdog calls when its wedged count changes. Per
//! accepted connection: one sum over the cores and one compare. No memory per
//! request, so the cost is O(cores) and never O(requests served).

use parking_lot::{Condvar, Mutex};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use nvs_host::RemoteWake;

use crate::admit::Admission;

/// The process's counters, one slot per core that serves.
///
/// Sized once, at boot, for `[server] workers`. A share of no slots is the
/// default every embedder and test that serves on one core gets, and it
/// checks nothing.
#[derive(Debug, Default)]
pub struct Share {
    slots: Box<[Slot]>,
    /// How many slots a core has taken. Only the first `claimed` are summed.
    claimed: AtomicUsize,
    /// Signalled each time a core takes its slot, for [`Share::wait_seated`].
    /// Taken only when a core takes its seat and by the boot, never by an
    /// accept.
    seating: (Mutex<()>, Condvar),
    /// Whether the share follows the watchdog's wedged count yet.
    followed: OnceLock<()>,
}

/// One core's counter and the wakes of its accept loops parked over the share.
///
/// Aligned to 128 bytes, so two cores' counters never share a cache line, and
/// so neither does the adjacent-line prefetch some CPUs pair them with.
#[derive(Debug, Default)]
#[repr(align(128))]
struct Slot {
    /// Connections open on this core plus queue jobs running on it. Written
    /// only by this core.
    load: AtomicUsize,
    /// Whether `wakes` may hold a wake. Read before the lock is taken.
    parked: AtomicBool,
    /// One wake per accept loop of this core parked over its share.
    wakes: Mutex<Vec<RemoteWake>>,
}

impl Slot {
    /// Wakes every accept loop parked in this slot.
    fn wake_parked(&self) {
        if !self.parked.swap(false, Ordering::AcqRel) {
            return;
        }
        let wakes = std::mem::take(&mut *self.wakes.lock());
        for wake in wakes {
            // A wake is a hint, and a failed one is read again by the loop's
            // next pass for any other reason.
            drop(wake.wake());
        }
    }
}

impl Share {
    /// A share for a process that serves on `cores` cores.
    #[must_use]
    pub fn for_cores(cores: usize) -> Self {
        let slots: Box<[Slot]> = (0..cores).map(|_| Slot::default()).collect();
        Self {
            slots,
            claimed: AtomicUsize::new(0),
            seating: (Mutex::new(()), Condvar::new()),
            followed: OnceLock::new(),
        }
    }

    /// Wakes every parked loop each time the watchdog's wedged count changes,
    /// from the first core's seat on. The callback holds the share weakly,
    /// so a server that ends frees it.
    pub(crate) fn follow(self: &Arc<Self>, admission: &Admission) {
        self.followed.get_or_init(|| {
            let share = Arc::downgrade(self);
            admission.on_wedged_change(move || {
                if let Some(share) = share.upgrade() {
                    for slot in share.claimed() {
                        slot.wake_parked();
                    }
                }
            });
        });
    }

    /// The slots the cores have taken.
    fn claimed(&self) -> &[Slot] {
        let claimed = self.claimed.load(Ordering::Acquire).min(self.slots.len());
        &self.slots[..claimed]
    }

    /// How many cores have taken their seat. The share divides the load over
    /// these cores alone, so a connection that arrives before a core is
    /// seated counts toward the cores already seated.
    #[must_use]
    pub fn seated(&self) -> usize {
        self.claimed().len()
    }

    /// Waits until `cores` cores are seated, for at most `within`, and
    /// answers whether they are. The boot calls it before it says the server
    /// is ready, so by then every core is counted: its tasks, its meter and
    /// its share. A core takes its seat in its first accept loop, after the
    /// loop has metered the core.
    pub fn wait_seated(&self, cores: usize, within: Duration) -> bool {
        let (lock, seated) = &self.seating;
        let mut guard = lock.lock();
        if self.seated() < cores {
            let _ = seated.wait_for(&mut guard, within);
        }
        self.seated() >= cores
    }

    /// The process's load divided by the live cores, rounded up.
    fn share(&self, admission: &Admission) -> usize {
        let slots = self.claimed();
        let total: usize = slots
            .iter()
            .map(|slot| slot.load.load(Ordering::Relaxed))
            .sum();
        let live = slots.len().saturating_sub(admission.wedged_cores()).max(1);
        total.div_ceil(live)
    }
}

thread_local! {
    /// The slot this thread took, and the share it took it in. A core's
    /// accept loops, one per listener, all count in the one slot.
    static TAKEN: RefCell<Option<(Weak<Share>, usize)>> = const { RefCell::new(None) };
}

/// One core's place in a [`Share`].
#[derive(Debug, Clone)]
pub struct Seat {
    share: Arc<Share>,
    index: usize,
}

impl Seat {
    /// This core's seat in `share`, taken by the core's first accept loop and
    /// found again by the others. `None` where the share has no slot left,
    /// which is every server built with no share: that core accepts with no
    /// check, as a server of one core does.
    #[must_use]
    pub fn take(share: &Arc<Share>) -> Option<Self> {
        TAKEN.with_borrow_mut(|taken| {
            if let Some((held, index)) = taken.as_ref()
                && std::ptr::eq(held.as_ptr(), Arc::as_ptr(share))
            {
                return Some(Self {
                    share: Arc::clone(share),
                    index: *index,
                });
            }
            let index = share
                .claimed
                .try_update(Ordering::AcqRel, Ordering::Acquire, |claimed| {
                    (claimed < share.slots.len()).then_some(claimed + 1)
                })
                .ok()?;
            *taken = Some((Arc::downgrade(share), index));
            // Under the lock, so a boot between its count and its wait is
            // woken. Once per core, at its start.
            let _held = share.seating.0.lock();
            share.seating.1.notify_all();
            Some(Self {
                share: Arc::clone(share),
                index,
            })
        })
    }

    /// This core's slot.
    fn slot(&self) -> &Slot {
        &self.share.slots[self.index]
    }

    /// This core's load now.
    #[must_use]
    pub fn load(&self) -> usize {
        self.slot().load.load(Ordering::Relaxed)
    }

    /// One more connection or job on this core. A load and a store: only this
    /// core writes its counter.
    pub fn enter(&self) {
        let load = &self.slot().load;
        load.store(load.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
    }

    /// One connection or job fewer on this core, which wakes this core's
    /// accept loops parked over the share.
    pub fn leave(&self) {
        let slot = self.slot();
        slot.load.store(
            slot.load.load(Ordering::Relaxed).saturating_sub(1),
            Ordering::Relaxed,
        );
        slot.wake_parked();
    }

    /// Whether this core holds more than its share of the process's load.
    #[must_use]
    pub fn over_share(&self, admission: &Admission) -> bool {
        self.load() > self.share.share(admission)
    }

    /// Readies a park over the share: leaves `wake` in this core's slot, reads
    /// the share again, and wakes the core with the lowest load at most the
    /// share. Returns `false` where the core is no longer over its share, and
    /// the caller then accepts instead of parking. The wake left behind then
    /// fires later as one extra pass of the loop.
    #[must_use]
    pub fn ready_to_park(&self, wake: RemoteWake, admission: &Admission) -> bool {
        let slot = self.slot();
        slot.wakes.lock().push(wake);
        slot.parked.store(true, Ordering::Release);
        let share = self.share.share(admission);
        if self.load() <= share {
            return false;
        }
        let lowest = self
            .share
            .claimed()
            .iter()
            .enumerate()
            .filter(|(index, other)| {
                *index != self.index
                    && other.parked.load(Ordering::Acquire)
                    && other.load.load(Ordering::Relaxed) <= share
            })
            .min_by_key(|(_, other)| other.load.load(Ordering::Relaxed));
        if let Some((_, lowest)) = lowest {
            lowest.wake_parked();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admit::Ceiling;
    use nvs_config::Capacity;

    fn admission() -> Admission {
        Admission::new(&Ceiling::of(&Capacity {
            configured: 10_000,
            per_request: None,
            budget: None,
        }))
    }

    /// Each thread is a core here, because a seat is taken per thread.
    fn seat_on_new_thread(share: &Arc<Share>) -> Seat {
        let share = Arc::clone(share);
        std::thread::spawn(move || Seat::take(&share).expect("the share had no slot left"))
            .join()
            .expect("the core thread panicked")
    }

    /// A core at its share takes one more, and a core past it stops.
    #[test]
    fn a_core_past_its_share_is_over_it() {
        let share = Arc::new(Share::for_cores(2));
        let admission = admission();
        let first = seat_on_new_thread(&share);
        let _second = seat_on_new_thread(&share);
        assert!(
            !first.over_share(&admission),
            "an idle core was over its share"
        );
        first.enter();
        assert!(
            !first.over_share(&admission),
            "a core at its share was over it"
        );
        first.enter();
        assert!(
            first.over_share(&admission),
            "a core past its share was not over it"
        );
        first.leave();
        assert!(
            !first.over_share(&admission),
            "a connection that ended left the core over"
        );
    }

    /// The accept loops of one core share its slot.
    #[test]
    fn a_core_takes_one_seat_for_every_listener() {
        let share = Arc::new(Share::for_cores(1));
        std::thread::spawn(move || {
            let one = Seat::take(&share).expect("the share had no slot");
            let two = Seat::take(&share).expect("the second listener found no seat");
            assert_eq!(one.index, two.index, "one core took two slots");
        })
        .join()
        .expect("the core thread panicked");
    }

    /// A share with no slots checks nothing.
    #[test]
    fn a_share_of_no_cores_gives_no_seat() {
        let share = Arc::new(Share::default());
        assert!(
            Seat::take(&share).is_none(),
            "a share of no slots gave a seat"
        );
    }
}
