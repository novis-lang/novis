//! A program's constant arrays, built once per core when the program loads.
//!
//! A class constant array, and an inline array literal whose entries are all
//! constants, is the same array every time the program reads it
//! (`rule:classes/a-constant-value-is-folded-when-the-program-compiles`). So
//! the compiled unit carries one recipe per such array, and each core builds
//! the arrays from those recipes once, as a [`ConstantArrays`]. Compiled code
//! reads slot `n` through [`nvs_array_constant`], which costs one reference
//! count and allocates nothing.
//!
//! **A program cannot tell.** The set holds one reference to each array at
//! every depth, worth [`super::CONSTANT_OWNER`] on its count, so a request
//! never holds the only one, and every writer copies before it writes. The
//! bias, not the one reference, is what keeps a writer from treating a
//! constant as unshared where a lowering bug handed it a reference it does
//! not own. Every array in it, at every depth, has its value index built with it
//! where it has 8 or more entries ([`super::value_index::indexed_now`]), so a
//! search of a constant never builds anything: the first `Core\Arr::contains`
//! is one lookup, and no request writes to a shared array's search state but
//! to read its index.
//!
//! **Why per core and not per process.** An array is not shared across threads:
//! its count and its table are [`std::cell::Cell`]s, and its index is hashed
//! with the core's own seed. One set per core keeps every one of them on the
//! thread that made it.
//!
//! **When it is built.** [`ConstantArrays::on_this_core`] is the one door. It
//! hands back the set this core already built for the recipes, and builds it
//! only where none is. A server core calls it when it takes a program version,
//! before it runs any request of it, and every context the version's code runs
//! on is armed with it ([`crate::Ctx::install_constant_arrays`]), so no read on
//! the request path builds one. A command-line run calls it once as it arms its
//! one context, which is its program's load.
//!
//! **When it is freed.** A set belongs to its program version. The core's
//! table keeps it while the unit's recipes are alive, and every context armed
//! with it holds it too. Once the unit is gone, the core's next rest or its
//! next load drops the table's handle ([`ConstantArrays::free_unheld`]), and
//! the last context that ran the version frees it.
//!
//! **What it spends**, as `rule:programs/memory-priority` requires: per core,
//! each constant array of the program and its index, for the version's
//! lifetime. It is sized by the program, never by traffic, and counted against
//! the process, never against the request that happened to arm the core first
//! ([`crate::budget::Detached`]). A read is one reference count and one call.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::{ArrayHeader, CONSTANT_OWNER, NvsArray};
use crate::ctx::Ctx;
use crate::object::FieldDefault;
use crate::value::Value;

thread_local! {
    /// Every set this core built, one per program version still alive.
    /// `const`-initialized, so its first read allocates nothing, and first
    /// touched by [`ConstantArrays::on_this_core`], never inside the
    /// allocator.
    static CORE: RefCell<Vec<Rc<ConstantArrays>>> = const { RefCell::new(Vec::new()) };
}

/// What the set adds to the count of each array it holds. Each array has two
/// references from the set: its slot or its parent array, and
/// [`ConstantArrays::held`]. With this, the set's share of the count is
/// exactly [`CONSTANT_OWNER`].
const SET_BIAS: usize = CONSTANT_OWNER - 2;

/// One program version's constant arrays on one core, by slot.
pub struct ConstantArrays {
    /// What the arrays were built from: the unit's own list, shared, so the
    /// core's table knows the version by it.
    recipes: Arc<[FieldDefault]>,
    /// Slot `n` is built from `recipes[n]`. The set owns one reference to each.
    arrays: Box<[NvsArray]>,
    /// Every array of the set at every depth, each holding one reference
    /// worth [`CONSTANT_OWNER`], so no writer sees any of them unshared.
    /// **What it spends:** one pointer per constant array, per core.
    held: Box<[NvsArray]>,
}

impl ConstantArrays {
    /// This core's set for `recipes`, built now where the core has none.
    ///
    /// Building one also drops the core's handle on every set whose unit is
    /// gone, as [`ConstantArrays::free_unheld`] does. A context still running
    /// that version keeps its own handle.
    #[must_use]
    pub fn on_this_core(recipes: &Arc<[FieldDefault]>) -> Rc<Self> {
        let found = CORE.with(|core| {
            core.borrow()
                .iter()
                .find(|set| Arc::ptr_eq(&set.recipes, recipes))
                .cloned()
        });
        if let Some(set) = found {
            return set;
        }
        let set = Rc::new(Self::build(recipes));
        Self::free_unheld();
        CORE.with(|core| core.borrow_mut().push(Rc::clone(&set)));
        set
    }

    /// Drops this core's handle on every set whose unit is gone, and returns
    /// how many it dropped. A set that no context holds either is freed now.
    ///
    /// A resting core calls it, so an unloaded version's arrays do not wait
    /// for the next load on the core (`rule:programs/memory-comes-back-to-its-baseline`).
    /// It costs one pass over the core's sets, and allocates only where a set
    /// is gone.
    pub fn free_unheld() -> usize {
        let gone = CORE.with(|core| {
            let mut core = core.borrow_mut();
            if !core
                .iter()
                .any(|held| Arc::strong_count(&held.recipes) == 1)
            {
                return Vec::new();
            }
            let (gone, kept): (Vec<Rc<Self>>, Vec<Rc<Self>>) = std::mem::take(&mut *core)
                .into_iter()
                .partition(|held| Arc::strong_count(&held.recipes) == 1);
            *core = kept;
            gone
        });
        // Released after the borrow ends, so a release can never find the
        // table borrowed.
        let count = gone.len();
        drop(gone);
        count
    }

    /// Every array of `recipes`, each with its index.
    fn build(recipes: &Arc<[FieldDefault]>) -> Self {
        let _process = crate::budget::Detached::begin();
        let mut held = Vec::new();
        let arrays = recipes
            .iter()
            .map(|recipe| built(recipe, &mut held))
            .collect();
        for array in &held {
            let header = array.header();
            header
                .refcount
                .set(header.refcount.get().saturating_add(SET_BIAS));
        }
        Self {
            recipes: Arc::clone(recipes),
            arrays,
            held: held.into_boxed_slice(),
        }
    }

    /// Slot `slot`'s array with one more reference, which the caller owns, or
    /// `None` past the last slot.
    #[must_use]
    pub fn get(&self, slot: usize) -> Option<NvsArray> {
        self.arrays.get(slot).cloned()
    }

    /// The recipes this set was built from, which a child context running the
    /// same code is armed with on its own core.
    #[must_use]
    pub fn recipes(&self) -> &Arc<[FieldDefault]> {
        &self.recipes
    }

    /// How many arrays the set has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.arrays.len()
    }

    /// Whether the set has no array.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.arrays.is_empty()
    }
}

impl Drop for ConstantArrays {
    fn drop(&mut self) {
        // Freed on the process's account, as it was built.
        let _process = crate::budget::Detached::begin();
        for array in &self.held {
            let header = array.header();
            header
                .refcount
                .set(header.refcount.get().saturating_sub(SET_BIAS));
        }
        drop(std::mem::take(&mut self.held));
        drop(std::mem::take(&mut self.arrays));
    }
}

impl std::fmt::Debug for ConstantArrays {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConstantArrays")
            .field("arrays", &self.arrays.len())
            .finish()
    }
}

/// The array `recipe` describes, with the index of every array in it. Each
/// array built, at every depth, is also pushed onto `held`. A recipe that is
/// not an array, which the compiler never writes here, gives the empty array.
fn built(recipe: &FieldDefault, held: &mut Vec<NvsArray>) -> NvsArray {
    let FieldDefault::Array(entries) = recipe else {
        return NvsArray::new();
    };
    let mut array = NvsArray::with_capacity(entries.len());
    for (key, entry) in entries {
        let value = match entry {
            FieldDefault::Array(_) => Value::array(built(entry, held)),
            other => other.materialize(),
        };
        array.set(crate::NvsStr::new(key.as_bytes()), value);
    }
    array.index_now();
    held.push(array.clone());
    array
}

/// Constant array slot `slot` of the program running on `ctx`, with one more
/// reference, which compiled code owns: `nvs_ir::InstKind::ConstArray`.
///
/// It cannot fail. A context armed with no set, or a slot past its end, gives
/// an empty array; the compiler numbers every slot it emits from the unit's
/// own list, so neither is reached.
///
/// # Safety
///
/// `ctx` must point to the live context the calling code runs on.
#[expect(
    unsafe_code,
    reason = "exporting an unmangled symbol is what makes compiled code able \
              to call this at all, and the context pointer is compiled code's own"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_constant(ctx: *const Ctx, slot: u64) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller passes the live context its frame runs on"
    )]
    let ctx = unsafe { &*ctx };
    usize::try_from(slot)
        .ok()
        .and_then(|slot| ctx.constant_arrays()?.get(slot))
        .unwrap_or_else(NvsArray::new)
        .into_raw()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::ConstantArrays;
    use crate::Value;
    use crate::object::FieldDefault;

    /// A recipe of the `int`s `0`…`n−1`.
    fn ints(n: i64) -> FieldDefault {
        FieldDefault::Array(
            (0..n)
                .map(|i| (i.to_string(), FieldDefault::Int(i)))
                .collect(),
        )
    }

    #[test]
    fn a_core_builds_a_set_once() {
        let recipes: Arc<[FieldDefault]> = Arc::from(vec![ints(3)]);
        let first = ConstantArrays::on_this_core(&recipes);
        let second = ConstantArrays::on_this_core(&recipes);
        assert!(std::rc::Rc::ptr_eq(&first, &second));
        let (a, b) = (
            first.get(0).expect("slot 0"),
            second.get(0).expect("slot 0"),
        );
        assert!(a.same(&b), "two reads are one array");
    }

    /// Compiled code owns one reference to the array it gets, and a slot that
    /// is not there gives an empty array and never a null.
    #[test]
    fn a_constant_read_by_compiled_code_has_one_reference_of_its_own() {
        fn read(ctx: &crate::Ctx, slot: u64) -> super::NvsArray {
            #[expect(
                unsafe_code,
                reason = "the context is live, and the handle takes the one reference given"
            )]
            // SAFETY: as the reason says.
            unsafe {
                super::NvsArray::from_raw(super::nvs_array_constant(ctx, slot))
            }
        }
        let recipes: Arc<[FieldDefault]> = Arc::from(vec![ints(3)]);
        let mut ctx = crate::Ctx::buffered();
        assert!(read(&ctx, 0).is_empty(), "a context with no set");
        ctx.install_constant_arrays(&recipes);
        let constant = ConstantArrays::on_this_core(&recipes)
            .get(0)
            .expect("slot 0");
        assert_eq!(constant.holders(), 1);
        let given = read(&ctx, 0);
        assert!(given.same(&constant));
        assert_eq!(constant.holders(), 2, "the reader has one reference");
        drop(given);
        assert_eq!(constant.holders(), 1, "and gives that one back");
        assert!(read(&ctx, 1).is_empty(), "a slot past the last one");
        assert!(read(&ctx, u64::MAX).is_empty());
    }

    #[test]
    fn a_constant_of_eight_entries_is_indexed_when_built() {
        let recipes: Arc<[FieldDefault]> = Arc::from(vec![
            ints(8),
            ints(7),
            FieldDefault::Array(vec![("0".to_owned(), ints(20))]),
        ]);
        let set = ConstantArrays::on_this_core(&recipes);
        assert!(set.get(0).expect("slot 0").is_indexed());
        assert!(!set.get(1).expect("slot 1").is_indexed());
        let outer = set.get(2).expect("slot 2");
        assert!(
            !outer.is_indexed(),
            "an array that holds an array is scanned"
        );
        let inner = outer.get(b"0").expect("slot 2 has a key `0`");
        let inner = inner.as_array().expect("an array");
        assert!(inner.is_indexed(), "a nested constant is indexed too");
        assert_eq!(
            set.get(0).expect("slot 0").find_value(Value::int(7)),
            Some(7)
        );
    }

    #[test]
    fn a_changed_copy_leaves_the_constant() {
        let recipes: Arc<[FieldDefault]> = Arc::from(vec![ints(10)]);
        let set = ConstantArrays::on_this_core(&recipes);
        let mut copy = set.get(0).expect("slot 0");
        copy.set_index(0, Value::int(99));
        let constant = set.get(0).expect("slot 0");
        assert!(!copy.same(&constant));
        assert_eq!(constant.find_value(Value::int(0)), Some(0));
        assert!(constant.is_indexed());
    }

    /// One `inout` write of `value` through `subject` at slot 0, with `walked`
    /// as the loop's array. The subject's reference is the caller's to give.
    fn inout_write(subject: *mut super::ArrayHeader, walked: &super::NvsArray, value: i64) -> i32 {
        let mut ctx = crate::Ctx::buffered();
        let args = [
            Value::from_array_ptr(subject),
            Value::from_array_ptr(walked.ptr.as_ptr()),
            Value::int(0),
            Value::int(value),
        ];
        #[expect(
            unsafe_code,
            reason = "the helper reads exactly four slots, and each pointer is live"
        )]
        let result = unsafe {
            crate::abi::call_unchecked(super::super::nvs_array_inout_write, &mut ctx, &args)
        };
        match result {
            Ok(out) => {
                let ptr = out.array_ptr().expect("the write gives back an array");
                #[expect(unsafe_code, reason = "the helper gave back the one reference it took")]
                drop(unsafe { super::NvsArray::from_raw(ptr) });
                crate::abi::OK
            }
            Err(status) => status,
        }
    }

    #[test]
    fn a_write_through_an_element_of_a_shared_array_stops_the_program() {
        // A constant held by the loop alone: the variable's reference is
        // missing, as a stale subject left by a lowering bug would be.
        let recipes: Arc<[FieldDefault]> = Arc::from(vec![ints(3)]);
        let set = ConstantArrays::on_this_core(&recipes);
        let walked = set.get(0).expect("slot 0");
        assert!(walked.refcount() > super::CONSTANT_OWNER);
        let status = inout_write(walked.ptr.as_ptr(), &walked, 99);
        assert_eq!(status, crate::abi::FATAL);
        assert_eq!(walked.get_index(0).and_then(Value::as_int), Some(0));
        assert_eq!(walked.holders(), 1, "the loop alone, unchanged");

        // The same for an array that is not constant: the loop alone holds it.
        let mut walked = super::NvsArray::new();
        walked.append(Value::int(1));
        let status = inout_write(walked.ptr.as_ptr(), &walked, 99);
        assert_eq!(status, crate::abi::FATAL);
        assert_eq!(walked.get_index(0).and_then(Value::as_int), Some(1));

        // A constant the variable holds is copied, and the constant stays.
        let walked = set.get(0).expect("slot 0");
        let variable = walked.clone().into_raw();
        let status = inout_write(variable, &walked, 99);
        assert_eq!(status, crate::abi::OK);
        assert_eq!(walked.get_index(0).and_then(Value::as_int), Some(0));
    }

    #[test]
    fn a_set_whose_unit_is_gone_leaves_the_core_at_the_next_load() {
        let old: Arc<[FieldDefault]> = Arc::from(vec![ints(3)]);
        let weak = std::rc::Rc::downgrade(&ConstantArrays::on_this_core(&old));
        drop(old);
        assert!(weak.upgrade().is_some(), "the core still holds it");
        let new: Arc<[FieldDefault]> = Arc::from(vec![ints(4)]);
        let _set = ConstantArrays::on_this_core(&new);
        assert!(weak.upgrade().is_none(), "the next load freed it");
    }
}
