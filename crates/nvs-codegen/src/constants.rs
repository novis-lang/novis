//! The program's constant arrays, numbered into the slots compiled code reads them by.
//!
//! Every [`nvs_ir::InstKind::ConstArray`] carries its recipe. This table gives each distinct
//! recipe of the program one slot, and the unit hands the recipes, in slot order, to every
//! context it arms (`nvs_runtime::Ctx::install_constant_arrays`). Compiled code reads slot `n`
//! with `nvs_array_constant(ctx, n)`.
//!
//! **A slot is a recorded read.** Code placed per source file keeps an unchanged function's
//! code, so a slot it baked in must still name the same recipe. A recipe is named by its key,
//! the BLAKE3 digest of how it prints, and each emit records the slot it read for that key
//! (`crate::pieces::Read::ConstArray`), as a static property's slot is recorded. Slots are
//! numbered in key order. A new recipe moves the slots after it, so a function that reads one
//! of those is emitted again.
//!
//! **What it spends:** per program, one key and one recipe per distinct constant array, for
//! the unit's lifetime.

use std::sync::Arc;

use nvs_ir::Program;
use nvs_runtime::FieldDefault;
use rustc_hash::FxHashMap;

/// The slot of every distinct constant array of a program, and the recipes in slot order.
#[derive(Debug, Default)]
pub(crate) struct ConstantSlots {
    /// Each recipe's key to its slot.
    by_key: FxHashMap<String, u32>,
    /// Slot `n` is built from `recipes[n]`.
    recipes: Arc<[FieldDefault]>,
}

impl ConstantSlots {
    /// Every constant array `program` reads, a stub's recorded ones among them, each once.
    ///
    /// Each recipe is keyed as `nvs-ir` wrote it and kept as `link` returns it, which
    /// links each class query row to the row built for it, so a key never prints an
    /// address.
    pub(crate) fn of(program: &Program, link: impl Fn(&FieldDefault) -> FieldDefault) -> Self {
        let mut keyed: std::collections::BTreeMap<String, &FieldDefault> =
            std::collections::BTreeMap::new();
        for function in &program.functions {
            for recipe in function.constant_arrays() {
                keyed.entry(key(recipe)).or_insert(recipe);
            }
        }
        let mut by_key = FxHashMap::default();
        let mut recipes = Vec::with_capacity(keyed.len());
        for (slot, (key, recipe)) in (0_u32..).zip(keyed) {
            by_key.insert(key, slot);
            recipes.push(link(recipe));
        }
        Self {
            by_key,
            recipes: recipes.into(),
        }
    }

    /// The slot of the recipe under `key`, or `None` when the program has none.
    pub(crate) fn slot(&self, key: &str) -> Option<u32> {
        self.by_key.get(key).copied()
    }

    /// The recipes, in slot order.
    pub(crate) fn recipes(&self) -> &Arc<[FieldDefault]> {
        &self.recipes
    }
}

/// A recipe's key: the BLAKE3 digest of how it prints, in lowercase hex. A `float` prints
/// exactly, so two recipes share a key only when they build the same array.
pub(crate) fn key(recipe: &FieldDefault) -> String {
    let digest = blake3::hash(format!("{recipe:?}").as_bytes());
    digest.to_hex().to_string()
}
