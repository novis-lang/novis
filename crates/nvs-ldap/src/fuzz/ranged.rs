//! The door to the merge of a ranged attribute, which is private to
//! `crate::ranged`. This module is that one's child, so it calls it without a
//! wider visibility.

use super::{Entry, Kind, complete_with, slice_of};

/// `entry` with its ranged attributes merged, and how many of `answers` were
/// used. Each follow-up takes the next one of `answers`, and an entry that has
/// none left no longer has the attribute.
///
/// # Errors
///
/// The kind of the merge's error.
pub fn ranges_merged(entry: Entry, answers: Vec<Entry>) -> Result<(Entry, usize), Kind> {
    let mut used = 0;
    let mut answers = answers.into_iter();
    let merged = complete_with(entry, |_, plain, from| match answers.next() {
        Some(answer) => {
            used += 1;
            slice_of(answer, plain, from)
        }
        None => Ok(None),
    });
    match merged {
        Ok(entry) => Ok((entry, used)),
        Err(error) => Err(error.kind()),
    }
}
