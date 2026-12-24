//! The door to the reader and the writer of a `Core\Queue\Id`'s text, which are
//! private to `crate::queue`.

use super::{ID_TEXT_MAX, TOKEN_BYTES, id_text, read_id, token_text};

/// The longest text of a job's id that is read.
pub const JOB_ID_MAX: usize = ID_TEXT_MAX;

/// The row number, the queue and the token's hex digits that `Core\Queue\Id::tryParse`
/// reads from `text`, or `None` where it reads none.
#[must_use]
pub fn job_id_read(text: &str) -> Option<(u64, String, String)> {
    read_id(text).ok()
}

/// The text `Core\Queue\Id::toString` writes for these three parts.
#[must_use]
pub fn job_id_text(row: u64, queue: &str, token: &str) -> String {
    id_text(row, queue, token)
}

/// `raw` as the hex digits a job's row holds.
#[must_use]
pub fn job_token(raw: &[u8; TOKEN_BYTES]) -> String {
    token_text(raw)
}
