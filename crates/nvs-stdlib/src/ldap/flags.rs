//! `Ldap\Ad\AccountFlags` and `Ldap\Ad\GroupType`: AD's two flag fields, as readonly objects with one `bool` reader per flag, `bits()` and an immutable `with`
//!
//! `rule:core-classes/ldap-value-types`. An object keeps
//! the integer AD wrote in its `bits` slot, so a bit no reader names is kept
//! and `bits()` returns it unchanged. Each reader finds its bit by its own
//! name in [`nvs_ldap::value::ACCOUNT_FLAGS`] or
//! [`nvs_ldap::value::GROUP_TYPE_FLAGS`], so the table there is the one list
//! of what a flag is.
//!
//! **Readers rather than properties**, for the reason
//! [`crate::registry::CoreTy::Instance`] states: a `Core` instance has no
//! property a program can reach.
//!
//! **Lockout and an expired password are computed by AD**, not stored in
//! `userAccountControl`. `AccountFlags` keeps
//! `msDS-User-Account-Control-Computed` in its `computed` slot, which `search`
//! requests whenever `userAccountControl` is selected, and `isLockedOut` and
//! `isPasswordExpired` read it. Where the entry did not carry it the slot is
//! `null`, and the two read `bits` as every other flag does. `with` has no
//! option for either, and a copy it returns keeps the `computed` slot.
//!
//! **`with` takes one `bool` option per settable flag, defaulting to `null`**
//! (`registry::Const::Null`), which is "leave this bit alone": the option's
//! type stays `bool`, so `{ disabled: null }` does not compile and the helper
//! sees exactly set, clear or not given.
//!
//! **`mustChangePassword` is `pwdLastSet = 0`**, kept as a `bool` in the
//! `mustChange` slot when the entry is read. `search` and `read` request
//! `pwdLastSet` whenever `userAccountControl` is selected, for the same
//! reason they request the computed attribute.

use nvs_ldap::value::{ACCOUNT_FLAGS as ACCOUNT_BITS, COMPUTED_ACCOUNT_FLAGS, Flag};
use nvs_ldap::value::{GROUP_TYPE_FLAGS as GROUP_BITS, has_flag, with_flags};
use nvs_runtime::{Fault, Value};

use super::{ACCOUNT_FLAGS, FLAGS_BITS_AT, FLAGS_COMPUTED_AT, FLAGS_MUST_CHANGE_AT, GROUP_TYPE};
use crate::registry::CoreClass;

/// An `Ad\AccountFlags` over `userAccountControl`'s `bits`, the computed
/// attribute's where the entry carried it, and whether `pwdLastSet` is `0`.
pub(super) fn account_flags_value(bits: i64, computed: Option<i64>, must_change: bool) -> Value {
    crate::instance::build(
        &ACCOUNT_FLAGS,
        [
            Value::int(bits),
            computed.map_or_else(Value::null, Value::int),
            Value::bool(must_change),
        ],
    )
}

/// An `Ad\GroupType` over `groupType`'s `bits`.
pub(super) fn group_type_value(bits: i64) -> Value {
    crate::instance::build(&GROUP_TYPE, [Value::int(bits)])
}

/// The integer in slot `at` of a `class` receiver, or `None` for `null`.
fn int_in(
    value: Value,
    class: &'static CoreClass,
    at: usize,
    member: &str,
) -> Result<Option<i64>, Fault> {
    let receiver = crate::instance::receiver(value, class, member)?;
    Ok(crate::instance::slot(receiver, at).as_int())
}

/// The `bits` a `class` receiver keeps.
fn bits_of(value: Value, class: &'static CoreClass, member: &str) -> Result<i64, Fault> {
    int_in(value, class, FLAGS_BITS_AT, member)?.ok_or_else(|| {
        // Unreachable from source: only this module builds these classes.
        Fault::fatal(format!(
            "{}::{member} expected an `int` in its `bits` slot",
            class.name
        ))
    })
}

/// The reader named `member`: whether its bit is set.
fn flag(
    args: &[Value],
    class: &'static CoreClass,
    flags: &[Flag],
    member: &str,
) -> Result<Value, Fault> {
    let bit = flags
        .iter()
        .find(|flag| flag.name == member)
        .map(|flag| flag.bit)
        .ok_or_else(|| {
            // Unreachable from source: every reader row names a flag.
            Fault::fatal(format!("{}::{member} names no flag", class.name))
        })?;
    let mut bits = bits_of(args[0], class, member)?;
    if class.name == ACCOUNT_FLAGS.name
        && bit & COMPUTED_ACCOUNT_FLAGS != 0
        && let Some(computed) = int_in(args[0], class, FLAGS_COMPUTED_AT, member)?
    {
        bits = computed;
    }
    Ok(Value::bool(has_flag(bits, bit)))
}

/// `bits` with each flag of `settable` whose option in `options` is a `bool`
/// set or cleared, by [`with_flags`]. `options` is `with`'s arguments after
/// the receiver, one per flag in `settable`'s order, and `null` for one the
/// call left out.
fn with_bits<'a>(bits: i64, settable: impl Iterator<Item = &'a Flag>, options: &[Value]) -> u32 {
    let changes = settable
        .zip(options)
        .filter_map(|(flag, option)| option.as_bool().map(|on| (flag.bit, on)));
    with_flags(bits, changes)
}

/// One helper per reader, the `address()` arms for all of them and for the
/// two `bits()` bodies below, and the table of readers the tests walk.
macro_rules! flag_helpers {
    ($($class:ident, $flags:ident => [$($symbol:ident => $name:literal),* $(,)?];)*) => {
        $($(
            nvs_runtime::nvs_helper! {
                /// One flag reader, found by its name by [`flag`].
                fn $symbol(_ctx, args: [1]) {
                    flag(args, &$class, $flags, $name)
                }
            }
        )*)*

        /// Each reader's helper, beside its class's name and its flag's.
        #[cfg_attr(
            not(test),
            expect(dead_code, reason = "only this module's tests walk every reader")
        )]
        const READERS: &[(nvs_runtime::Helper, &str, &str)] =
            &[$($(($symbol::HELPER, $class.name, $name),)*)*];

        /// Each reader's symbol beside the name of the flag it reads. A
        /// reader's own name says what the flag means, so it is not the flag's.
        #[cfg(test)]
        pub(super) const FLAG_OF: &[(&str, &str)] = &[$($((stringify!($symbol), $name),)*)*];

        /// The address of one of this module's symbols, or `None` for a
        /// symbol that belongs to another module. See [`crate::address`].
        pub(super) fn address(symbol: &str) -> Option<*const u8> {
            Some(match symbol {
                $($(stringify!($symbol) => ($symbol as *const ()).cast(),)*)*
                "nvs_core_ldap_ad_account_flags_bits" => {
                    (nvs_core_ldap_ad_account_flags_bits as *const ()).cast()
                }
                "nvs_core_ldap_ad_group_type_bits" => {
                    (nvs_core_ldap_ad_group_type_bits as *const ()).cast()
                }
                "nvs_core_ldap_ad_account_flags_must_change_password" => {
                    (nvs_core_ldap_ad_account_flags_must_change_password as *const ()).cast()
                }
                "nvs_core_ldap_ad_account_flags_with" => {
                    (nvs_core_ldap_ad_account_flags_with as *const ()).cast()
                }
                "nvs_core_ldap_ad_group_type_with" => {
                    (nvs_core_ldap_ad_group_type_with as *const ()).cast()
                }
                _ => return None,
            })
        }
    };
}

flag_helpers! {
    ACCOUNT_FLAGS, ACCOUNT_BITS => [
        nvs_core_ldap_ad_account_flags_has_logon_script => "script",
        nvs_core_ldap_ad_account_flags_is_disabled => "disabled",
        nvs_core_ldap_ad_account_flags_is_home_directory_required => "homeDirectoryRequired",
        nvs_core_ldap_ad_account_flags_is_locked_out => "lockedOut",
        nvs_core_ldap_ad_account_flags_is_password_not_required => "passwordNotRequired",
        nvs_core_ldap_ad_account_flags_allows_reversible_encryption => "reversibleEncryption",
        nvs_core_ldap_ad_account_flags_is_temporary_duplicate_account => "temporaryDuplicateAccount",
        nvs_core_ldap_ad_account_flags_is_normal_account => "normalAccount",
        nvs_core_ldap_ad_account_flags_is_interdomain_trust_account => "interdomainTrustAccount",
        nvs_core_ldap_ad_account_flags_is_workstation_trust_account => "workstationTrustAccount",
        nvs_core_ldap_ad_account_flags_is_server_trust_account => "serverTrustAccount",
        nvs_core_ldap_ad_account_flags_has_non_expiring_password => "passwordNeverExpires",
        nvs_core_ldap_ad_account_flags_is_mns_logon_account => "mnsLogonAccount",
        nvs_core_ldap_ad_account_flags_is_smartcard_required => "smartcardRequired",
        nvs_core_ldap_ad_account_flags_is_trusted_for_delegation => "trustedForDelegation",
        nvs_core_ldap_ad_account_flags_is_not_delegated => "notDelegated",
        nvs_core_ldap_ad_account_flags_uses_des_key_only => "useDesKeyOnly",
        nvs_core_ldap_ad_account_flags_is_preauth_not_required => "noPreauthRequired",
        nvs_core_ldap_ad_account_flags_is_password_expired => "passwordExpired",
        nvs_core_ldap_ad_account_flags_is_trusted_to_authenticate_for_delegation => "trustedToAuthenticateForDelegation",
        nvs_core_ldap_ad_account_flags_is_partial_secrets_account => "partialSecretsAccount",
    ];
    GROUP_TYPE, GROUP_BITS => [
        nvs_core_ldap_ad_group_type_is_system_group => "system",
        nvs_core_ldap_ad_group_type_is_global => "global",
        nvs_core_ldap_ad_group_type_is_domain_local => "domainLocal",
        nvs_core_ldap_ad_group_type_is_universal => "universal",
        nvs_core_ldap_ad_group_type_is_app_basic_group => "appBasic",
        nvs_core_ldap_ad_group_type_is_app_query_group => "appQuery",
        nvs_core_ldap_ad_group_type_is_security_group => "security",
    ];
}

nvs_runtime::nvs_helper! {
    /// `$flags->bits(): int` — `userAccountControl` as AD wrote it, with
    /// every bit no reader names.
    fn nvs_core_ldap_ad_account_flags_bits(_ctx, args: [1]) {
        Ok(Value::int(bits_of(args[0], &ACCOUNT_FLAGS, "bits")?))
    }
}

nvs_runtime::nvs_helper! {
    /// `$type->bits(): int` — `groupType` as AD wrote it, which is negative
    /// for a security group.
    fn nvs_core_ldap_ad_group_type_bits(_ctx, args: [1]) {
        Ok(Value::int(bits_of(args[0], &GROUP_TYPE, "bits")?))
    }
}

nvs_runtime::nvs_helper! {
    /// `$flags->mustChangePassword(): bool` — whether the entry's
    /// `pwdLastSet` was `0`.
    fn nvs_core_ldap_ad_account_flags_must_change_password(_ctx, args: [1]) {
        let member = "mustChangePassword";
        let receiver = crate::instance::receiver(args[0], &ACCOUNT_FLAGS, member)?;
        let must_change = crate::instance::slot(receiver, FLAGS_MUST_CHANGE_AT).as_bool();
        Ok(Value::bool(must_change.unwrap_or(false)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$flags->with({...}): Ad\AccountFlags` — a copy with the named flags
    /// set or cleared. The computed attribute and `mustChangePassword` are
    /// kept as they were, because no option changes them.
    fn nvs_core_ldap_ad_account_flags_with(_ctx, args: [20]) {
        let member = "with";
        let settable = ACCOUNT_BITS
            .iter()
            .filter(|flag| flag.bit & COMPUTED_ACCOUNT_FLAGS == 0);
        let bits = with_bits(bits_of(args[0], &ACCOUNT_FLAGS, member)?, settable, &args[1..]);
        let computed = int_in(args[0], &ACCOUNT_FLAGS, FLAGS_COMPUTED_AT, member)?;
        let receiver = crate::instance::receiver(args[0], &ACCOUNT_FLAGS, member)?;
        let must_change = crate::instance::slot(receiver, FLAGS_MUST_CHANGE_AT).as_bool();
        Ok(account_flags_value(
            i64::from(bits),
            computed,
            must_change.unwrap_or(false),
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$type->with({...}): Ad\GroupType` — a copy with the named flags set
    /// or cleared, signed as AD writes `groupType`.
    fn nvs_core_ldap_ad_group_type_with(_ctx, args: [8]) {
        let bits = with_bits(bits_of(args[0], &GROUP_TYPE, "with")?, GROUP_BITS.iter(), &args[1..]);
        Ok(group_type_value(i64::from(bits.cast_signed())))
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, OutputSink, Value, call};

    use super::*;

    /// Every member of both classes, end to end through `call`. A reader of a
    /// flag AD computes reads the computed attribute, every other reader reads
    /// `bits`, and a bit no reader names is kept by `bits` and by `with`.
    // covers: Core\Ldap\Ad\AccountFlags::hasLogonScript, Core\Ldap\Ad\AccountFlags::isDisabled
    // covers: Core\Ldap\Ad\AccountFlags::isHomeDirectoryRequired, Core\Ldap\Ad\AccountFlags::isLockedOut
    // covers: Core\Ldap\Ad\AccountFlags::isPasswordNotRequired, Core\Ldap\Ad\AccountFlags::allowsReversibleEncryption
    // covers: Core\Ldap\Ad\AccountFlags::isTemporaryDuplicateAccount, Core\Ldap\Ad\AccountFlags::isNormalAccount
    // covers: Core\Ldap\Ad\AccountFlags::isInterdomainTrustAccount, Core\Ldap\Ad\AccountFlags::isWorkstationTrustAccount
    // covers: Core\Ldap\Ad\AccountFlags::isServerTrustAccount, Core\Ldap\Ad\AccountFlags::hasNonExpiringPassword
    // covers: Core\Ldap\Ad\AccountFlags::isMnsLogonAccount, Core\Ldap\Ad\AccountFlags::isSmartcardRequired
    // covers: Core\Ldap\Ad\AccountFlags::isTrustedForDelegation, Core\Ldap\Ad\AccountFlags::isNotDelegated
    // covers: Core\Ldap\Ad\AccountFlags::usesDesKeyOnly, Core\Ldap\Ad\AccountFlags::isPreauthNotRequired
    // covers: Core\Ldap\Ad\AccountFlags::isPasswordExpired, Core\Ldap\Ad\AccountFlags::isTrustedToAuthenticateForDelegation
    // covers: Core\Ldap\Ad\AccountFlags::isPartialSecretsAccount, Core\Ldap\Ad\AccountFlags::bits
    // covers: Core\Ldap\Ad\AccountFlags::mustChangePassword, Core\Ldap\Ad\AccountFlags::with
    // covers: Core\Ldap\Ad\GroupType::isSystemGroup, Core\Ldap\Ad\GroupType::isGlobal
    // covers: Core\Ldap\Ad\GroupType::isDomainLocal, Core\Ldap\Ad\GroupType::isUniversal
    // covers: Core\Ldap\Ad\GroupType::isAppBasicGroup, Core\Ldap\Ad\GroupType::isAppQueryGroup
    // covers: Core\Ldap\Ad\GroupType::isSecurityGroup, Core\Ldap\Ad\GroupType::bits
    // covers: Core\Ldap\Ad\GroupType::with
    #[test]
    fn every_reader_reads_its_own_bit_and_with_keeps_the_rest() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        // `0x40` is named by no reader. `isLockedOut` is set only in the
        // computed attribute, so its reader must read that one.
        let account = account_flags_value(0x202 | 0x40, Some(0x10), true);
        let group = group_type_value(-2_147_483_646);
        let set = [
            "disabled",
            "normalAccount",
            "lockedOut",
            "global",
            "security",
        ];
        for &(reader, class, name) in READERS {
            let receiver = if class == ACCOUNT_FLAGS.name {
                account
            } else {
                group
            };
            let read = call(reader, &mut ctx, &[receiver]).expect("a reader never throws");
            assert_eq!(read.as_bool(), Some(set.contains(&name)), "{class}::{name}");
        }

        let read = |ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]| {
            call(member, ctx, args).expect("a flag member never throws")
        };
        let bits = read(
            &mut ctx,
            nvs_core_ldap_ad_account_flags_bits::HELPER,
            &[account],
        );
        assert_eq!(bits.as_int(), Some(0x242));
        let must_change = nvs_core_ldap_ad_account_flags_must_change_password::HELPER;
        assert_eq!(
            read(&mut ctx, must_change, &[account]).as_bool(),
            Some(true)
        );
        let group_bits = read(&mut ctx, nvs_core_ldap_ad_group_type_bits::HELPER, &[group]);
        assert_eq!(group_bits.as_int(), Some(-2_147_483_646));

        // `with({ disabled: false })`: the second settable flag is cleared, and
        // the unnamed bit, the computed attribute and `pwdLastSet` are kept.
        let mut options = vec![Value::null(); 19];
        options[1] = Value::bool(false);
        let enabled = read(
            &mut ctx,
            nvs_core_ldap_ad_account_flags_with::HELPER,
            &[&[account][..], &options].concat(),
        );
        let enabled_bits = read(
            &mut ctx,
            nvs_core_ldap_ad_account_flags_bits::HELPER,
            &[enabled],
        );
        assert_eq!(enabled_bits.as_int(), Some(0x240));
        let locked = read(
            &mut ctx,
            nvs_core_ldap_ad_account_flags_is_locked_out::HELPER,
            &[enabled],
        );
        assert_eq!(locked.as_bool(), Some(true));
        assert_eq!(
            read(&mut ctx, must_change, &[enabled]).as_bool(),
            Some(true)
        );

        // `with({ security: false })` on a global security group returns the
        // distribution group's positive number.
        let mut options = vec![Value::null(); 7];
        options[6] = Value::bool(false);
        let distribution = read(
            &mut ctx,
            nvs_core_ldap_ad_group_type_with::HELPER,
            &[&[group][..], &options].concat(),
        );
        let distribution_bits = read(
            &mut ctx,
            nvs_core_ldap_ad_group_type_bits::HELPER,
            &[distribution],
        );
        assert_eq!(distribution_bits.as_int(), Some(2));

        #[expect(
            unsafe_code,
            reason = "this test owns the four objects it built, and every helper \
                      borrowed rather than consumed them"
        )]
        unsafe {
            for value in [account, group, enabled, distribution] {
                drop(nvs_runtime::OwnedValue::from_raw(value));
            }
        }
    }
}
