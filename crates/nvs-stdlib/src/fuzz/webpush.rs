//! The door to the reader of a push subscription, which is private to
//! `crate::webpush`. This module is that one's child, so it reads it without a
//! wider visibility.

use super::{AUTH_LEN, POINT_LEN, SALT_LEN, encrypt, read_subscription};

/// The longest subscription the reader takes.
pub const PUSH_MAX_SUBSCRIPTION: usize = super::MAX_SUBSCRIPTION;

/// A push subscription's values.
#[derive(Debug, PartialEq, Eq)]
pub struct PushSubscription {
    /// The push service's address.
    pub endpoint: String,
    /// The browser's P-256 public key, uncompressed.
    pub p256dh: [u8; POINT_LEN],
    /// The browser's authentication secret.
    pub auth: [u8; AUTH_LEN],
}

/// `text` read as `Core\WebPush\Subscription` reads it, or `None` where it is
/// refused.
#[must_use]
pub fn push_subscription(text: &str) -> Option<PushSubscription> {
    let read = read_subscription(text).ok()?;
    Some(PushSubscription {
        endpoint: read.endpoint,
        p256dh: read.p256dh,
        auth: read.auth,
    })
}

/// The bytes of one message with `payload` for `subscription`, with a fixed
/// salt and a fixed sender key, or `None` where the encryption is refused.
#[must_use]
pub fn push_message(subscription: &PushSubscription, payload: &[u8]) -> Option<Vec<u8>> {
    encrypt(
        payload,
        &subscription.p256dh,
        &subscription.auth,
        &[9; SALT_LEN],
        &[7; 32],
    )
    .ok()
}
