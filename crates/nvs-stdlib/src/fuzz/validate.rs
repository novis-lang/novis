//! The door to the checks of `Core\Validate`, which are private to
//! `crate::validate`.

use super::{is_email_address, is_hostname, is_mac_address};

/// What `Core\Validate::isEmail` returns for `text`.
#[must_use]
pub fn valid_email(text: &str) -> bool {
    is_email_address(text)
}

/// What `Core\Validate::isDomain` returns for `text`.
#[must_use]
pub fn valid_domain(text: &str) -> bool {
    is_hostname(text)
}

/// What `Core\Validate::isMac` returns for `text`.
#[must_use]
pub fn valid_mac(text: &str) -> bool {
    is_mac_address(text)
}
