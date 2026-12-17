//! A hook a compile's step timer sets, so a crate below the compiler can name the parts of its
//! own step. `nvs-cli`'s `NOVIS_STEP_TIMES` line installs it, and `nvs-types`' check and
//! `nvs-lsp`'s session mark their parts with [`part`].
//!
//! It is for diagnosis, like that line: nothing reads a time it gives. Cost where no hook is set:
//! one thread-local read per part. Where one is set, the hook's own cost.

use std::cell::Cell;

/// A part of a step that a crate below the compiler times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The check's whole-program tables before the walk: enums, constants, attributes,
    /// deprecations, test code and restrictions.
    Tables,
    /// The check's signatures, folded from each file's part or built whole.
    Signatures,
    /// The check's loop over the files: each walked file, and each kept output taken.
    Files,
    /// The copy of each kept check output the check's loop takes.
    Copy,
    /// The session's surfaces, kept, refit or built for a check.
    Surfaces,
    /// The session's compare of each kept output's recorded reads with the surfaces.
    Moved,
}

/// The function a part's start (`true`) and end (`false`) are given to.
pub type Hook = fn(Part, bool);

thread_local! {
    static HOOK: Cell<Option<Hook>> = const { Cell::new(None) };
}

/// Sets the hook of this thread, or clears it with `None`.
pub fn set_hook(hook: Option<Hook>) {
    HOOK.with(|cell| cell.set(hook));
}

/// One part being timed, from [`part`] until it is dropped.
#[derive(Debug)]
pub struct Mark {
    open: Option<(Hook, Part)>,
}

/// Starts `part` on this thread's hook, until the [`Mark`] is dropped.
#[must_use]
pub fn part(part: Part) -> Mark {
    let hook = HOOK.with(Cell::get);
    if let Some(hook) = hook {
        hook(part, true);
    }
    Mark {
        open: hook.map(|hook| (hook, part)),
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        if let Some((hook, part)) = self.open {
            hook(part, false);
        }
    }
}
