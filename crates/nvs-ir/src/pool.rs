//! Maps a pass builds once per function and drops at the function's end, kept per thread with
//! their room so the next function fills them with no allocation.
//!
//! **What it spends:** per thread that runs the passes, one spare map of each kind, with the
//! room of the largest function's map the thread built. A map with room for more than
//! [`SPARE_ROOM`] entries is freed instead, so each spare stays under about 300 KB.

use std::cell::RefCell;
use std::thread::LocalKey;

use rustc_hash::FxHashMap;

use crate::ids::ValueId;
use crate::ir::Function;
use crate::ty::Ty;

/// The most entries a spare map's room may hold. A map with more room is freed when it drops.
const SPARE_ROOM: usize = 1 << 14;

/// A map taken from its thread's spare, which goes back to that spare when it drops.
pub(crate) struct PooledMap<K: 'static, V: 'static> {
    map: FxHashMap<K, V>,
    spare: &'static LocalKey<RefCell<FxHashMap<K, V>>>,
}

impl<K, V> PooledMap<K, V> {
    /// The thread's spare map, empty, with room for at least `room` entries.
    fn take(spare: &'static LocalKey<RefCell<FxHashMap<K, V>>>, room: usize) -> Self
    where
        K: Eq + std::hash::Hash,
    {
        let mut map = spare
            .try_with(|spare| std::mem::take(&mut *spare.borrow_mut()))
            .unwrap_or_default();
        map.reserve(room);
        Self { map, spare }
    }
}

impl<K, V> std::ops::Deref for PooledMap<K, V> {
    type Target = FxHashMap<K, V>;

    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl<K, V> Drop for PooledMap<K, V> {
    fn drop(&mut self) {
        if self.map.capacity() > SPARE_ROOM {
            return;
        }
        self.map.clear();
        let map = &mut self.map;
        let _ = self.spare.try_with(|spare| {
            let mut spare = spare.borrow_mut();
            if spare.capacity() < map.capacity() {
                *spare = std::mem::take(map);
            }
        });
    }
}

thread_local! {
    static TYPES: RefCell<FxHashMap<ValueId, Ty>> = RefCell::new(FxHashMap::default());
    static BLOCK_INDEX: RefCell<FxHashMap<u32, usize>> = RefCell::new(FxHashMap::default());
    static DEFINITIONS: RefCell<FxHashMap<ValueId, (usize, usize)>> =
        RefCell::new(FxHashMap::default());
}

/// Frees the thread's pooled maps.
pub(crate) fn free_spares() {
    TYPES.take();
    BLOCK_INDEX.take();
    DEFINITIONS.take();
}

/// Every value's type in `f`, in the thread's spare map.
pub(crate) fn types(f: &Function) -> PooledMap<ValueId, Ty> {
    let typed = || {
        f.blocks
            .iter()
            .flat_map(|block| &block.insts)
            .filter_map(|inst| Some((inst.result?, inst.ty?)))
    };
    let mut tys = PooledMap::take(&TYPES, typed().count());
    tys.map.extend(typed());
    tys
}

/// Where each value of `f` is defined, as its block's position and its instruction's, in the
/// thread's spare map.
pub(crate) fn definitions(f: &Function) -> PooledMap<ValueId, (usize, usize)> {
    let count = f
        .blocks
        .iter()
        .flat_map(|block| &block.insts)
        .filter(|inst| inst.result.is_some())
        .count();
    let mut defs = PooledMap::take(&DEFINITIONS, count);
    for (b, block) in f.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            if let Some(v) = inst.result {
                defs.map.insert(v, (b, i));
            }
        }
    }
    defs
}

/// Each block's position in `f.blocks`, by its id, in the thread's spare map.
pub(crate) fn block_index(f: &Function) -> PooledMap<u32, usize> {
    let mut index = PooledMap::take(&BLOCK_INDEX, f.blocks.len());
    index.map.extend(
        f.blocks
            .iter()
            .enumerate()
            .map(|(at, block)| (block.id.index(), at)),
    );
    index
}
