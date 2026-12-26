//! `nvs run`'s wall clock: the thread that stops a run at its `[limits] wall_time`
//! (`rule:errors/on-limit`).
//!
//! A served request is stopped at its `wall_time` by `nvs_host::watchdog`'s sweep, which
//! reads the deadline once per interval. A run is timed to the instant: one thread that
//! sleeps until the run's deadline, then raises [`nvs_runtime::SafepointFlags::WALL_TIME`] and expires the
//! deadline through the run's [`SafepointView`]. The flag stops compiled code at its next
//! poll, and the deadline stops a helper loop already running. A sleeping task reaches
//! neither, so `Core\Time::sleep` ends at the deadline itself. `nvs_host::watchdog`'s
//! sweep, which a run starts for its CPU limit, stops the run at the deadline too. Whichever
//! of the three reaches it first claims the stop ([`SafepointView::stop_at_wall_time`]),
//! so a later first raise never lands inside the handler. The `Core\Fatal::onLimit`
//! handler runs with the flag lowered, in a wall-time slice counted from its own entry
//! ([`SafepointView::wall_slice_end`]). The thread raises the flag once more at the
//! slice's end, which stops a handler that overruns it.
//!
//! The deadline is the tree's ([`SafepointView::wall_deadline`]), so `Core\Config::set`
//! may move it. The thread files a wake through [`SafepointView::watch_wall_time`] before
//! each wait and reads the deadline again when it fires. A run that starts with no
//! `wall_time` starts no thread: the same wake starts one, the first time a `wall_time`
//! is set.
//!
//! **What it spends:** one thread for the length of a run that has a `wall_time`, asleep
//! until the deadline, the number moving or the handler's slice ending, and nothing for a
//! run that never has one.

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use nvs_runtime::{SafepointFlags, SafepointView};
use parking_lot::Mutex;

/// What the clock's thread is told.
enum Event {
    /// The run's `wall_time` moved, so the deadline is read again.
    Moved,
    /// The run is over.
    Stop,
}

/// The clock for one run, stopped and joined when this drops.
pub(crate) struct WallClock {
    view: SafepointView,
    stop: Sender<Event>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

/// Starts the clock for the run `view` is a view of: at once for a run with a
/// `wall_time`, and otherwise the first time one is set.
pub(crate) fn start(view: SafepointView) -> WallClock {
    let (stop, events) = crossbeam_channel::unbounded();
    let thread = Arc::new(Mutex::new(None));
    let begin = {
        let view = view.clone();
        let moved = stop.clone();
        let thread = Arc::clone(&thread);
        move || {
            let spawned = std::thread::Builder::new()
                .name("nvs-wall-clock".to_owned())
                .spawn(move || watch(&view, &moved, &events));
            // A thread the platform will not start leaves the run under no
            // wall-time limit, as a platform with no CPU clock leaves it under no
            // CPU limit.
            if let Ok(handle) = spawned {
                *thread.lock() = Some(handle);
            }
        }
    };
    if view.wall_deadline().is_some() {
        begin();
    } else {
        view.watch_wall_time(Box::new(begin));
    }
    WallClock { view, stop, thread }
}

/// The thread's body: waits for the deadline, reading it again each time it
/// moves, and stops the run when it passes.
fn watch(view: &SafepointView, moved: &Sender<Event>, events: &Receiver<Event>) {
    loop {
        // Filed before the deadline is read, so a move between the two still
        // sends the thread round again.
        let wake = moved.clone();
        view.watch_wall_time(Box::new(move || {
            let _ = wake.send(Event::Moved);
        }));
        let event = match view.wall_deadline() {
            Some(at) => {
                events.recv_timeout(at.saturating_duration_since(std::time::Instant::now()))
            }
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match event {
            Ok(Event::Moved) => {}
            Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // A sleep that ended at the deadline may have stopped the run
                // first, and then its handler is running and this raise is skipped.
                view.stop_at_wall_time();
                view.expire_deadline();
                stop_at_slice_end(view, moved, events);
                return;
            }
        }
    }
}

/// After the stop: waits for the `Core\Fatal::onLimit` handler's wall-time slice
/// and raises [`SafepointFlags::WALL_TIME`] and expires the deadline once more at
/// its end, which stops a handler that overruns it. The slice opens when the handler starts
/// ([`SafepointView::wall_slice_end`]), so a handler that starts late still gets
/// all of it. A run with no handler opens no slice. The flag is still raised
/// then, and the thread waits for the run to end.
fn stop_at_slice_end(view: &SafepointView, moved: &Sender<Event>, events: &Receiver<Event>) {
    loop {
        // Filed before the slice is read, so a slice that opens between the two
        // still sends the thread round again.
        let wake = moved.clone();
        view.watch_wall_time(Box::new(move || {
            let _ = wake.send(Event::Moved);
        }));
        let event = match view.wall_slice_end() {
            Some(end) => {
                events.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
            }
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match event {
            Ok(Event::Moved) => {}
            Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // The flag stops the handler between two calls, and the deadline
                // stops the call it is inside.
                view.request(SafepointFlags::WALL_TIME);
                view.expire_deadline();
                return;
            }
        }
    }
}

impl Drop for WallClock {
    fn drop(&mut self) {
        // The wake still filed holds a sender, and for a run that never set a
        // `wall_time` it is the closure that would have started the thread.
        drop(self.view.unwatch_wall_time());
        let _ = self.stop.send(Event::Stop);
        let handle = self.thread.lock().take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}
