//! The set of locals definitely assigned on the path being checked, which
//! [`crate::locals`]' walk threads through a function body.
//!
//! A branch is checked on the same [`Live`] as the code around it, never on
//! a copy: [`Live::mark`] records where the branch starts, and
//! [`Live::rewind`] takes back exactly the names assigned since then and
//! returns them. A join then puts back the names every way out assigned. So
//! a branch costs what it assigns, and a function of `n` statements checks in
//! time linear in `n` however many locals are live at each branch.
//!
//! That rests on one invariant: between a mark and its rewind, the set only
//! grows, and every name it gains is in the log. [`Live::insert`] is the only
//! way in, and a nested rewind takes back only names gained after its own
//! mark, so the invariant holds at every depth. There is no `remove`: a name
//! that must not survive a branch, such as a `catch` binding, is dropped from
//! the list the rewind returns.
//!
//! Each name is one shared string, in the set and in the log. A name the body's
//! [`LocalScope`] declares is the scope's own string ([`Live::insert_in`]), so a
//! declared local's name is copied once per body. Any other name is copied when
//! it is first assigned, and a name assigned again copies nothing. The memory
//! spent is one copy of each name, per function body being checked, freed when
//! the body is done.
//!
//! A dropped [`Live`] gives its emptied set and log to its thread, and the next
//! body's [`Live::with_room`] takes them, so a body allocates neither. **What it
//! spends:** per thread that checks bodies, at most [`SPARE_LISTS`] emptied sets
//! and logs of at most [`SPARE_ROOM`] names each, for as long as the thread lives.

use std::cell::RefCell;
use std::sync::Arc;

use rustc_hash::FxHashSet;

use crate::locals::LocalScope;

/// Where a branch starts, from [`Live::mark`].
#[derive(Clone, Copy)]
pub(crate) struct Mark(usize);

/// The locals definitely assigned so far, and the order they were assigned
/// in, so a branch can be taken back. See the module doc.
#[derive(Default)]
pub(crate) struct Live {
    set: FxHashSet<Arc<str>>,
    log: Vec<Arc<str>>,
}

/// How many emptied sets and logs a thread keeps: one per body being checked at
/// once, which an anonymous function's body nests.
const SPARE_LISTS: usize = 4;

/// The most names an emptied set or log may have room for and still be kept.
const SPARE_ROOM: usize = 256;

/// One body's emptied set and log.
type Spare = (FxHashSet<Arc<str>>, Vec<Arc<str>>);

thread_local! {
    /// The emptied sets and logs of the bodies this thread has finished.
    static SPARE: RefCell<Vec<Spare>> = const { RefCell::new(Vec::new()) };
}

/// Frees the thread's spare live sets.
pub(crate) fn free_spares() {
    SPARE.take();
}

impl Drop for Live {
    fn drop(&mut self) {
        if self.set.capacity() == 0
            || self.set.capacity() > SPARE_ROOM
            || self.log.capacity() > SPARE_ROOM
        {
            return;
        }
        let mut set = std::mem::take(&mut self.set);
        let mut log = std::mem::take(&mut self.log);
        set.clear();
        log.clear();
        // A thread being torn down keeps nothing.
        let _ = SPARE.try_with(|spare| {
            if let Ok(mut spare) = spare.try_borrow_mut()
                && spare.len() < SPARE_LISTS
            {
                spare.push((set, log));
            }
        });
    }
}

impl Live {
    /// An empty set with room for `names` names, so a body's parameters fill it with no rehash.
    /// It is a set and log an earlier body emptied, when its thread kept one.
    pub(crate) fn with_room(names: usize) -> Self {
        let mut live = SPARE
            .try_with(|spare| {
                spare
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut spare| spare.pop())
            })
            .ok()
            .flatten()
            .map_or_else(Self::default, |(set, log)| Self { set, log });
        live.set.reserve(names);
        // `reserve` keeps a growing list's smallest room of 4, which a body's later locals use.
        live.log.reserve(names);
        live
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.set.contains(name)
    }

    /// Marks `name` assigned. A name already assigned is left as it is, and
    /// copies nothing.
    pub(crate) fn insert(&mut self, name: &str) {
        if !self.set.contains(name) {
            self.add(Arc::from(name));
        }
    }

    /// Marks `name` assigned, sharing the string `scope` declared it with. A name `scope` does
    /// not declare is copied, as [`Self::insert`] does.
    pub(crate) fn insert_in(&mut self, scope: &LocalScope, name: &str) {
        if !self.set.contains(name) {
            let shared = scope.shared_name(name).unwrap_or_else(|| Arc::from(name));
            self.add(shared);
        }
    }

    /// Marks a name already shared assigned, with no copy.
    pub(crate) fn insert_shared(&mut self, name: Arc<str>) {
        if !self.set.contains(&name) {
            self.add(name);
        }
    }

    fn add(&mut self, name: Arc<str>) {
        self.set.insert(Arc::clone(&name));
        self.log.push(name);
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark(self.log.len())
    }

    /// Takes back every name assigned since `mark` and returns them.
    pub(crate) fn rewind(&mut self, mark: Mark) -> Vec<Arc<str>> {
        let added = self.log.split_off(mark.0);
        for name in &added {
            self.set.remove(name);
        }
        added
    }

    /// Marks every name in `names` assigned.
    pub(crate) fn extend(&mut self, names: Vec<Arc<str>>) {
        for name in names {
            self.insert_shared(name);
        }
    }

    /// Keeps, of the names assigned since `mark`, only the ones `other` also
    /// assigned: the join of two ways out of a branch that both start at
    /// `mark`.
    pub(crate) fn intersect_since(&mut self, mark: Mark, other: &[Arc<str>]) {
        let other: FxHashSet<&str> = other.iter().map(|name| &**name).collect();
        let mut kept = Vec::new();
        for name in self.log.split_off(mark.0) {
            if other.contains(&*name) {
                kept.push(name);
            } else {
                self.set.remove(&name);
            }
        }
        self.log.extend(kept);
    }
}

/// The names every list in `ways` assigned, or `None` when there are no
/// ways at all. Each list is what one way out of a branch assigned past the
/// same mark.
pub(crate) fn assigned_on_every_way(ways: Vec<Vec<Arc<str>>>) -> Option<Vec<Arc<str>>> {
    let mut ways = ways.into_iter();
    let mut common = ways.next()?;
    for way in ways {
        let way: FxHashSet<&str> = way.iter().map(|name| &**name).collect();
        common.retain(|name| way.contains(&**name));
    }
    Some(common)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(names: &[&str]) -> Live {
        let mut live = Live::default();
        for name in names {
            live.insert(name);
        }
        live
    }

    #[test]
    fn a_rewind_returns_what_the_branch_assigned_and_leaves_the_rest() {
        let mut l = live(&["a"]);
        let m = l.mark();
        l.insert("a");
        l.insert("b");
        assert_eq!(l.rewind(m), vec![Arc::<str>::from("b")]);
        assert!(l.contains("a"));
        assert!(!l.contains("b"));
    }

    #[test]
    fn a_nested_rewind_takes_back_only_its_own_names() {
        let mut l = live(&[]);
        let outer = l.mark();
        l.insert("a");
        let inner = l.mark();
        l.insert("b");
        l.rewind(inner);
        assert!(l.contains("a"));
        assert_eq!(l.rewind(outer), vec![Arc::from("a")]);
    }

    #[test]
    fn a_join_keeps_the_names_both_ways_assigned() {
        let mut l = live(&["p"]);
        let m = l.mark();
        l.insert("a");
        l.insert("b");
        l.intersect_since(m, &[Arc::from("b"), Arc::from("c")]);
        assert!(l.contains("p") && l.contains("b"));
        assert!(!l.contains("a") && !l.contains("c"));
        assert_eq!(l.rewind(m), vec![Arc::<str>::from("b")]);
    }

    #[test]
    fn every_way_must_assign_a_name_for_it_to_be_kept() {
        let ways = vec![
            vec![Arc::from("a"), Arc::from("b")],
            vec![Arc::<str>::from("b")],
            vec![Arc::from("b"), Arc::from("c")],
        ];
        assert_eq!(
            assigned_on_every_way(ways),
            Some(vec![Arc::<str>::from("b")])
        );
        assert_eq!(assigned_on_every_way(Vec::new()), None);
    }
}
