//! The one place a failed TLS handshake is worded for the person who can fix it, for every
//! outbound client: `Core\Http\Client`, `Core\Mail`, `Core\Ldap`, `Core\Db` and the shared cache.
//! `rule:security/a-failed-tls-connection-names-its-fix` says what every such message holds: what
//! happened with its values, who can fix it, and the fix.
//!
//! [`advice`] words the [`Diagnosis`] `nvs_host::tls` decides against the connection's
//! [`Settings`]. A certificate from a CA this host does not trust, a self-signed one and one sent
//! without its intermediate name the block's `tls_ca_file` and `[tls.client] roots`, or `roots`
//! alone for an address the program wrote. A certificate for another name lists the names it is
//! for and names the setting that holds the address, never a CA setting. For every other cause,
//! [`advice`] returns `None` and the caller keeps the error `rustls` gave.
//!
//! The wording lives here and not in `nvs-ldap` or `nvs-db`, because only this layer knows the
//! block's name. It costs one check of the error, on a handshake that already failed.

use std::io;

use nvs_host::tls::Diagnosis;

/// Where the address and the trusted CAs of a failed connection were set.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Settings<'a> {
    /// An operator's block. `block` is its dotted name, such as `ldap.corp`, and `address` is the
    /// key in it that holds the address, such as `url` or `host`.
    Block { block: &'a str, address: &'a str },
    /// An operator's block with no `tls_ca_file` key, such as `[cache.shared]`. Only
    /// `[tls.client] roots` adds a CA for it.
    BlockWithoutCaFile { block: &'a str, address: &'a str },
    /// An address the program wrote, such as `Core\Ldap::open`'s `url`.
    Program,
}

/// The sentences that say why the handshake with `host` failed and which setting fixes it, or
/// `None` for a failure no setting fixes.
pub(crate) fn advice(why: &io::Error, host: &str, settings: Settings<'_>) -> Option<String> {
    fix_for(&nvs_host::tls::diagnosis(why)?, host, settings)
}

/// [`advice`] for a diagnosis a driver kept beside its own error.
pub(crate) fn fix_for(diagnosis: &Diagnosis, host: &str, settings: Settings<'_>) -> Option<String> {
    let names = match diagnosis {
        Diagnosis::OtherName(names) => names,
        Diagnosis::UntrustedCa { .. }
        | Diagnosis::SelfSigned { .. }
        | Diagnosis::MissingIntermediate { .. } => {
            return Some(unknown_issuer(settings));
        }
        _ => return None,
    };
    let fix = match settings {
        Settings::Block { block, address } | Settings::BlockWithoutCaFile { block, address } => {
            format!("Set `[{block}] {address}` to")
        }
        Settings::Program => "Connect to".to_owned(),
    };
    Some(if names.is_empty() {
        format!("Its certificate is not for `{host}`. {fix} a name the certificate is for.")
    } else {
        let listed: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
        format!(
            "Its certificate is for {}, and not for `{host}`. {fix} one of those names.",
            listed.join(", ")
        )
    })
}

/// The sentences for a certificate from a CA nobody here trusts.
///
/// A block's hint names `tls_ca_file` first and `tls_pin` second, and never `tls_verify`: a hint
/// must not steer a reader to the widest relaxation
/// (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
fn unknown_issuer(settings: Settings<'_>) -> String {
    let (fix, block) = match settings {
        Settings::Block { block, .. } => (
            format!(
                "set `[{block}] tls_ca_file` to a PEM file of that CA, or add it to \
                 `[tls.client] roots`"
            ),
            Some(block),
        ),
        Settings::BlockWithoutCaFile { block, .. } => {
            ("add it to `[tls.client] roots`".to_owned(), Some(block))
        }
        Settings::Program => ("add it to `[tls.client] roots`".to_owned(), None),
    };
    let pin = block.map_or_else(String::new, |block| {
        format!(
            " If the certificate is self-signed, set `[{block}] tls_pin` to the `sha256//` hash \
             of its public key, and list the host in `[capabilities.tls] pin`."
        )
    });
    format!(
        "Its certificate is signed by a CA this host does not trust. If the server uses a \
         private or company CA, {fix}.{pin}"
    )
}

/// `"<member>: the TLS handshake with `<host>` did not complete."`, then [`advice`], or the
/// error itself where no setting fixes it.
pub(crate) fn handshake_failed(
    member: &str,
    host: &str,
    why: &io::Error,
    settings: Settings<'_>,
) -> String {
    match advice(why, host, settings) {
        Some(fix) => format!("{member}: the TLS handshake with `{host}` did not complete. {fix}"),
        None => format!("{member}: the TLS handshake with `{host}` did not complete — {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error `rustls` gave, as a handshake returns it.
    fn failed(error: rustls::CertificateError) -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidCertificate(error),
        )
    }

    /// An unknown issuer names the block's `tls_ca_file` and `[tls.client] roots`, then its
    /// `tls_pin`, and never `tls_verify`. An address the program wrote gets only the roots.
    #[test]
    fn an_unknown_issuer_names_the_ca_settings() {
        let why = failed(rustls::CertificateError::UnknownIssuer);
        let block = Settings::Block {
            block: "ldap.corp",
            address: "url",
        };
        let said = advice(&why, "dc.example.com", block).expect("a fix is named");
        assert!(
            said.contains("`[ldap.corp] tls_ca_file`") && said.contains("`[tls.client] roots`"),
            "{said}"
        );
        let ca = said.find("tls_ca_file").expect("the CA file is named");
        let pin = said
            .find("`[ldap.corp] tls_pin`")
            .expect("the pin is named");
        assert!(ca < pin, "the CA file comes first: {said}");
        assert!(!said.contains("tls_verify"), "{said}");
        let cache = Settings::BlockWithoutCaFile {
            block: "cache.shared",
            address: "url",
        };
        let said = advice(&why, "cache.example.com", cache).expect("a fix is named");
        assert!(
            said.contains("`[cache.shared] tls_pin`") && !said.contains("tls_ca_file"),
            "{said}"
        );
        let said = advice(&why, "dc.example.com", Settings::Program).expect("a fix is named");
        assert!(
            said.contains("`[tls.client] roots`") && !said.contains("tls_ca_file"),
            "{said}"
        );
    }

    /// A certificate for another name, reported without its names, names the address setting and
    /// no CA setting.
    #[test]
    fn a_certificate_for_another_name_names_the_address_setting() {
        let why = failed(rustls::CertificateError::NotValidForName);
        let block = Settings::Block {
            block: "db.main",
            address: "host",
        };
        let said = advice(&why, "10.0.0.5", block).expect("a fix is named");
        assert!(
            said.contains("not for `10.0.0.5`") && said.contains("`[db.main] host`"),
            "{said}"
        );
        assert!(
            !said.contains("roots") && !said.contains("tls_ca_file"),
            "{said}"
        );
    }

    /// Any other failure has no advice, and the message keeps the error.
    #[test]
    fn another_failure_keeps_its_error() {
        let why = failed(rustls::CertificateError::Expired);
        assert_eq!(advice(&why, "a.example", Settings::Program), None);
        let said = handshake_failed("Core\\Ldap::open", "a.example", &why, Settings::Program);
        assert!(said.contains("Expired"), "{said}");
    }
}
