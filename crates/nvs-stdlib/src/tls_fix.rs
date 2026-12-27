//! The one place a failed TLS connection is worded for the person who can fix it, for every
//! outbound client: `Core\Http\Client`, `Core\Mail`, `Core\Imap`, `Core\FileTransfer`,
//! `Core\Ldap`, `Core\Db`, the shared cache and the mail OAuth token fetch.
//! `rule:security/a-failed-tls-connection-names-its-fix` says what every such message holds: what
//! happened with its values, who can fix it, and the fix.
//!
//! [`explain`] words every [`Diagnosis`] `nvs_host::tls` decides against the connection's
//! [`Settings`]. The fixer is one of three: this host's `nvs.toml`, the program, or the server's
//! operator. Where the fix is a setting, the message names the block and the key. A cause with two
//! likely fixers names both, the likelier one first. No message names `tls_verify`, because a hint
//! must not steer a reader to the widest relaxation
//! (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
//!
//! The wording lives here and not in `nvs-ldap` or `nvs-db`, because only this layer knows the
//! block's name. It costs one formatted string, on a connection that already failed.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use nvs_host::tls::{Diagnosis, Flaw, Upgrade};
use nvs_runtime::server_text;

/// Where the address and the trust of a failed connection were set.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Settings<'a> {
    /// An operator's block with a `tls_ca_file` and a `tls_pin` key. `block` is its dotted name,
    /// such as `ldap.corp`, `address` is the key that holds the address, such as `url` or
    /// `host`, and `mode` is the key that holds the block's TLS mode where it has one, such as
    /// `tls`.
    Block {
        block: &'a str,
        address: &'a str,
        mode: Option<&'a str>,
    },
    /// An operator's block with no `tls_ca_file` key, such as `[cache.shared]`. Only
    /// `[tls.client] roots` adds a CA for it. `pin` says whether the block has a `tls_pin` key
    /// that applies to this connection.
    BlockWithoutCaFile {
        block: &'a str,
        address: &'a str,
        pin: bool,
    },
    /// An address the program wrote, such as `Core\Ldap::open`'s `url`. `own_ca` says the call
    /// named its own CAs with `tlsCa`, and `identity` says the call takes a client certificate.
    Program { own_ca: bool, identity: bool },
    /// An address a person gave an `nvs` command, such as a dependency's URL for `nvs package`.
    /// The command has no `tlsCa`, `tlsPin` or `identity`, so only `[tls.client] roots` trusts a
    /// CA for it.
    Command,
}

/// `"the TLS connection to `<host>` failed."`, then [`explain`], for an error a TLS handshake
/// or session returned, or `None` for any other error.
pub(crate) fn advice(
    why: &io::Error,
    host: &str,
    port: u16,
    settings: Settings<'_>,
) -> Option<String> {
    Some(failure(
        &nvs_host::tls::diagnosis(why)?,
        host,
        port,
        settings,
    ))
}

/// `"<member>: the TLS connection to `<host>` failed."`, then [`explain`]. An error that carries
/// no diagnosis is worded as a failure this host did not expect, with its text.
pub(crate) fn handshake_failed(
    member: &str,
    host: &str,
    port: u16,
    why: &io::Error,
    settings: Settings<'_>,
) -> String {
    format!("{member}: {}", connection_failed(host, port, why, settings))
}

/// `"<member>: the TLS connection to `<host>` failed."`, then [`explain`], for a server that did
/// not start TLS when this host asked it to.
pub(crate) fn upgrade_failed(
    member: &str,
    host: &str,
    port: u16,
    upgrade: Upgrade,
    settings: Settings<'_>,
) -> String {
    format!(
        "{member}: {}",
        failure(&Diagnosis::NotOffered(upgrade), host, port, settings)
    )
}

/// [`handshake_failed`] without the member.
pub(crate) fn connection_failed(
    host: &str,
    port: u16,
    why: &io::Error,
    settings: Settings<'_>,
) -> String {
    let diagnosis =
        nvs_host::tls::diagnosis(why).unwrap_or_else(|| Diagnosis::Other(why.to_string()));
    failure(&diagnosis, host, port, settings)
}

/// How every message [`failure`] words begins, which [`is_failure`] finds in an error's message.
const OPENING: &str = "the TLS connection to `";

/// `"the TLS connection to `<host>` failed."`, then [`explain`].
pub(crate) fn failure(
    diagnosis: &Diagnosis,
    host: &str,
    port: u16,
    settings: Settings<'_>,
) -> String {
    format!(
        "{OPENING}{host}` failed. {}",
        explain(diagnosis, host, port, settings)
    )
}

/// Whether `message`, an error a client call threw, has a message [`failure`] worded, so a
/// recorded request files it as a `tls` fault (`crate::site`). A member's name or a block's
/// prefix may come before it.
pub(crate) fn is_failure(message: &str) -> bool {
    message.contains(OPENING)
}

/// What happened, who can fix it and the fix, for a connection to `host` on `port`.
pub(crate) fn explain(
    diagnosis: &Diagnosis,
    host: &str,
    port: u16,
    settings: Settings<'_>,
) -> String {
    match diagnosis {
        Diagnosis::UntrustedCa { issuer } => {
            let what = match issuer {
                Some(issuer) => format!(
                    "The server's certificate is signed by `{}`, a CA this host does not trust.",
                    server_text(issuer)
                ),
                None => "The server's certificate is signed by a CA this host does not trust."
                    .to_owned(),
            };
            format!("{what} {}", trust_ca(settings, "that CA"))
        }
        Diagnosis::SelfSigned { subject } => format!(
            "The server sent a self-signed certificate for `{subject}`. No CA signed it, so \
             this host does not trust it. {}",
            trust_self_signed(settings),
            subject = server_text(subject)
        ),
        Diagnosis::MissingIntermediate { issuer } => format!(
            "The server sent only its own certificate, and this host does not trust its issuer \
             `{issuer}`. A server usually also sends the intermediate CA certificate that links \
             it to a trusted CA. The server's operator must configure the full certificate chain. \
             A browser may still open the site, because browsers download the missing \
             certificate themselves. {}",
            private_issuer(settings, issuer),
            issuer = server_text(issuer)
        ),
        Diagnosis::OtherName(names) => other_name(names, host, settings),
        Diagnosis::Expired { not_after, now } => {
            let date = not_after.map_or_else(
                || "The server's certificate has expired".to_owned(),
                |at| format!("The server's certificate expired on {}", when(at)),
            );
            format!(
                "{date}{}. The server's operator must renew the certificate. If the clock of this \
                 host is wrong, the person who runs this host must correct it.",
                clock(*now)
            )
        }
        Diagnosis::NotYetValid { not_before, now } => {
            let date = not_before.map_or_else(
                || "The server's certificate is not valid yet".to_owned(),
                |at| format!("The server's certificate is valid only from {}", when(at)),
            );
            format!(
                "{date}{}. If the clock of this host is wrong, the person who runs this host must \
                 correct it. Otherwise, the server's operator must install a certificate that is \
                 valid now.",
                clock(*now)
            )
        }
        Diagnosis::Revoked => "The CA that issued the server's certificate has revoked it. The \
                               server's operator must install a new certificate."
            .to_owned(),
        Diagnosis::BadCertificate(flaw) => {
            let what = match flaw {
                Flaw::Signature => "The signature on the server's certificate is not valid.",
                Flaw::Algorithm => {
                    "The server's certificate is signed with an algorithm this host does not accept."
                }
                Flaw::Encoding => "The server's certificate cannot be read.",
                Flaw::Purpose => "The server's certificate is not allowed for a TLS server.",
                Flaw::CriticalExtension => {
                    "The server's certificate has a critical extension this host does not know."
                }
            };
            format!("{what} The server's operator must install a valid certificate.")
        }
        Diagnosis::PinMismatch { presented } => pin_mismatch(presented, settings),
        Diagnosis::NotTls => format!(
            "Port {port} on `{host}` answered with data that is not TLS. The port may expect \
             plain text, or a command such as `STARTTLS` before TLS starts. {}",
            the_port(settings)
        ),
        Diagnosis::ClosedDuringHandshake => format!(
            "Port {port} on `{host}` closed the connection during the TLS handshake. The port may \
             not expect TLS. {} If the port is right, the server may not accept this host's TLS \
             versions or ciphers. The server's operator can find the reason in the server's log.",
            the_port(settings)
        ),
        Diagnosis::TimedOut => format!(
            "Port {port} on `{host}` did not finish the TLS handshake in time. A firewall may \
             block the connection, or the port may not expect TLS. {}",
            the_port(settings)
        ),
        Diagnosis::VersionNotAccepted { floor } => {
            if *floor == "1.2" {
                "The server does not accept TLS 1.2 or 1.3, the versions this host offers. The \
                 server's operator must turn on TLS 1.2 or 1.3."
                    .to_owned()
            } else {
                format!(
                    "The server does not accept TLS {floor}, and this host offers no older version. \
                     The server's operator can turn on TLS {floor}. Otherwise, this host's \
                     `nvs.toml` can set `[tls.client] min_version` to `1.2`. That setting applies \
                     to every connection."
                )
            }
        }
        Diagnosis::NoCommonCipher => "The server and this host have no cipher suite, key \
                                      exchange or signature algorithm in common. The server's \
                                      operator must turn on a modern cipher suite, such as one \
                                      with AES-GCM or ChaCha20."
            .to_owned(),
        Diagnosis::ClientCertificateRequired => client_certificate(settings),
        Diagnosis::NotOffered(upgrade) => not_offered(upgrade, host, port, settings),
        Diagnosis::Other(text) => format!(
            "This host did not expect this error: {}. The server's operator can look for the \
             reason in the server's log.",
            text.trim_end_matches('.')
        ),
    }
}

/// The fix for a certificate whose CA, `which`, nobody here trusts.
fn trust_ca(settings: Settings<'_>, which: &str) -> String {
    match settings {
        Settings::Block { block, .. } => format!(
            "If the server uses a private or company CA, set `[{block}] tls_ca_file` to a PEM \
             file of {which} in this host's `nvs.toml`. You can also add the file to \
             `[tls.client] roots`."
        ),
        Settings::BlockWithoutCaFile { .. }
        | Settings::Program { own_ca: false, .. }
        | Settings::Command => format!(
            "If the server uses a private or company CA, add a PEM file of {which} to \
             `[tls.client] roots` in this host's `nvs.toml`."
        ),
        Settings::Program { own_ca: true, .. } => format!(
            "The program named its own CAs with `tlsCa`, and {which} is not one of them. The \
             program must add the CA's certificate to `tlsCa`."
        ),
    }
}

/// The fix for a self-signed certificate: a pin under its grant, or the certificate as a CA.
fn trust_self_signed(settings: Settings<'_>) -> String {
    let grant = "The host must also be listed in `[capabilities.tls] pin`.";
    match settings {
        Settings::Block { block, .. } => format!(
            "If you trust this server, set `[{block}] tls_pin` in this host's `nvs.toml` to the \
             `sha256//` hash of its public key. {grant} Setting `[{block}] tls_ca_file` to the \
             certificate's file also works."
        ),
        Settings::BlockWithoutCaFile {
            block, pin: true, ..
        } => format!(
            "If you trust this server, set `[{block}] tls_pin` in this host's `nvs.toml` to the \
             `sha256//` hash of its public key. {grant} Adding the certificate's file to \
             `[tls.client] roots` also works."
        ),
        Settings::BlockWithoutCaFile { pin: false, .. } | Settings::Command => "If you trust this \
                                                                               server, add the \
                                                           certificate's file to `[tls.client] \
                                                           roots` in this host's `nvs.toml`."
            .to_owned(),
        Settings::Program { own_ca: false, .. } => "If you trust this server, the program can \
                                                    pass the `sha256//` hash of its public key \
                                                    in `tlsPin`. This host's `nvs.toml` must \
                                                    list the host in `[capabilities.tls] pin`. \
                                                    Adding the certificate's file to \
                                                    `[tls.client] roots` also works."
            .to_owned(),
        Settings::Program { own_ca: true, .. } => "If you trust this server, the program can \
                                                   add the certificate to `tlsCa`, or pass the \
                                                   `sha256//` hash of its public key in \
                                                   `tlsPin`."
            .to_owned(),
    }
}

/// The second fix for a missing intermediate: `issuer` may be a private CA that signs server
/// certificates directly.
fn private_issuer(settings: Settings<'_>, issuer: &str) -> String {
    let fix = match settings {
        Settings::Block { block, .. } => format!(
            "set `[{block}] tls_ca_file` to a PEM file of it in this host's `nvs.toml`. You can \
             also add the file to `[tls.client] roots`"
        ),
        Settings::BlockWithoutCaFile { .. }
        | Settings::Program { own_ca: false, .. }
        | Settings::Command => {
            "add a PEM file of it to `[tls.client] roots` in this host's `nvs.toml`".to_owned()
        }
        Settings::Program { own_ca: true, .. } => {
            "the program must add its certificate to `tlsCa`".to_owned()
        }
    };
    format!(
        "If `{}` is a private CA that signs server certificates directly, {fix}.",
        server_text(issuer)
    )
}

/// The most names a message lists before it says how many more there are.
const NAMES_SHOWN: usize = 4;

/// A certificate for other names: the names, and the setting that holds the address.
fn other_name(names: &[String], host: &str, settings: Settings<'_>) -> String {
    let what = if names.is_empty() {
        format!("The server's certificate is not for `{host}`.")
    } else {
        let mut listed: Vec<String> = names
            .iter()
            .take(NAMES_SHOWN)
            .map(|name| format!("`{}`", server_text(name)))
            .collect();
        if names.len() > NAMES_SHOWN {
            listed.push(format!("{} more", names.len() - NAMES_SHOWN));
        }
        format!(
            "The server's certificate is for {}, and not for `{host}`.",
            listed.join(", ")
        )
    };
    let target = if names.is_empty() {
        "a name the certificate is for"
    } else {
        "one of those names"
    };
    let fix = match settings {
        Settings::Block { block, address, .. }
        | Settings::BlockWithoutCaFile { block, address, .. } => {
            format!("Set `[{block}] {address}` in this host's `nvs.toml` to {target}.")
        }
        Settings::Program { .. } => format!("The program must connect to {target}."),
        Settings::Command => format!("You must connect to {target}."),
    };
    format!("{what} {fix}")
}

/// A pin that names another key: the presented key, and where the pin is set.
fn pin_mismatch(presented: &str, settings: Settings<'_>) -> String {
    let (names, set) = match settings {
        Settings::Block { block, .. } | Settings::BlockWithoutCaFile { block, .. } => (
            format!("`[{block}] tls_pin` names a different key"),
            format!("set `[{block}] tls_pin` to it in this host's `nvs.toml`"),
        ),
        Settings::Program { .. } => (
            "the call's `tlsPin` names a different key".to_owned(),
            "the program must pass it in `tlsPin`".to_owned(),
        ),
        Settings::Command => (
            "the pin for this address names a different key".to_owned(),
            "change the pin to it".to_owned(),
        ),
    };
    format!(
        "The server's public key is `{presented}`, and {names}. If the server's operator changed \
         the key, confirm the new value with them. Then {set}. Otherwise, another server is \
         answering at this address."
    )
}

/// The fix for a port that does not speak TLS, or does not answer it.
fn the_port(settings: Settings<'_>) -> String {
    match settings {
        Settings::Block {
            block,
            mode: Some(mode),
            ..
        } => format!(
            "This host's `nvs.toml` must name the server's TLS port in `[{block}]`. \
             `[{block}] {mode}` must match what that port expects."
        ),
        Settings::Block { block, .. } | Settings::BlockWithoutCaFile { block, .. } => {
            format!("This host's `nvs.toml` must name the server's TLS port in `[{block}]`.")
        }
        Settings::Program { .. } => {
            "The program must connect to the port where this server expects TLS.".to_owned()
        }
        Settings::Command => {
            "You must connect to the port where this server expects TLS.".to_owned()
        }
    }
}

/// A server that ended the handshake because this connection sent no client certificate.
fn client_certificate(settings: Settings<'_>) -> String {
    let what = "The server asked for a client certificate, and this connection sent none.";
    match settings {
        Settings::Program { identity: true, .. } => {
            format!("{what} The program must pass a client certificate and its key in `identity`.")
        }
        Settings::Program {
            identity: false, ..
        } => format!(
            "{what} This call has no option for a client certificate. The server's operator must \
             allow connections without one."
        ),
        Settings::Block { block, .. } | Settings::BlockWithoutCaFile { block, .. } => format!(
            "{what} `[{block}]` has no setting for a client certificate. The server's operator \
             must allow connections without one."
        ),
        Settings::Command => format!(
            "{what} This command cannot send a client certificate. The server's operator must \
             allow connections without one."
        ),
    }
}

/// A server that did not start TLS when it was asked, by the protocol that asked. The server's
/// setting each message names is the one its own manual gives.
fn not_offered(upgrade: &Upgrade, host: &str, port: u16, settings: Settings<'_>) -> String {
    match upgrade {
        Upgrade::Smtp | Upgrade::Imap => format!(
            "The server on port {port} of `{host}` does not offer `STARTTLS`, the command that \
             starts TLS. The server's operator can turn on `STARTTLS`. {}",
            implicit(settings, if *upgrade == Upgrade::Smtp { 465 } else { 993 })
        ),
        Upgrade::Ftp { reply } => format!(
            "The server answered `AUTH TLS`, the command that starts TLS, with `{reply}`. The \
             server's operator can turn on TLS for FTP. {}",
            implicit(settings, 990)
        ),
        Upgrade::Ldap { reply } => {
            let fix = match settings {
                Settings::Block { block, address, .. }
                | Settings::BlockWithoutCaFile { block, address, .. } => format!(
                    "Set `[{block}] {address}` in this host's `nvs.toml` to an `ldaps://` URL, \
                     usually on port 636."
                ),
                Settings::Program { .. } => {
                    "The program can connect to an `ldaps://` URL, usually on port 636.".to_owned()
                }
                Settings::Command => {
                    "You can connect to an `ldaps://` URL, usually on port 636.".to_owned()
                }
            };
            format!(
                "The server did not start TLS after the StartTLS request. It answered: {reply}. \
                 {fix} Otherwise, the server's operator must turn on StartTLS."
            )
        }
        Upgrade::PostgresOff => "The server answered that it does not accept TLS. The server's \
                                 operator must set `ssl = on` in the server's `postgresql.conf`. \
                                 The settings `ssl_cert_file` and `ssl_key_file` name its \
                                 certificate and key."
            .to_owned(),
        Upgrade::PostgresError => format!(
            "The server answered the request for TLS with an error. A server that is not \
             PostgreSQL does this, and so does a PostgreSQL server too old for TLS. {}",
            which_server(settings, "PostgreSQL")
        ),
        Upgrade::PostgresByte(byte) => format!(
            "The server answered the request for TLS with the byte `0x{byte:02x}`. A PostgreSQL \
             server answers `S` or `N`, so this port may belong to another kind of server. {}",
            which_server(settings, "PostgreSQL")
        ),
        Upgrade::MySql { missing } => {
            let what = match missing.as_slice() {
                [] | ["TLS"] => "The server does not offer TLS.".to_owned(),
                [rest @ .., last] => format!(
                    "The server does not offer {} and {last}. This host needs all of them.",
                    rest.join(", ")
                ),
            };
            format!(
                "{what} The server's operator must turn on TLS. In MySQL and in MariaDB, the \
                 server settings `ssl_cert` and `ssl_key` name its certificate and key."
            )
        }
        Upgrade::SqlServer { encryption } => {
            let offered = match encryption {
                0x00 => "it encrypts only the login".to_owned(),
                0x02 => "it does not support encryption".to_owned(),
                other => format!("its encryption setting is `0x{other:02X}`"),
            };
            format!(
                "The server answered that {offered}. This host needs the whole connection \
                 encrypted. The server's operator must give the instance a certificate. Then they \
                 must set `Force Encryption` to `Yes` in SQL Server Configuration Manager."
            )
        }
    }
}

/// The fix on this host's side for a server that has a port for implicit TLS, usually `usual`.
fn implicit(settings: Settings<'_>, usual: u16) -> String {
    match settings {
        Settings::Block {
            block,
            mode: Some(mode),
            ..
        } => format!(
            "Otherwise, set `[{block}] {mode}` to `\"implicit\"` in this host's `nvs.toml`. Then set \
             `[{block}] port` to the server's TLS port, usually {usual}."
        ),
        Settings::Block { block, .. } | Settings::BlockWithoutCaFile { block, .. } => format!(
            "Otherwise, set `[{block}] port` in this host's `nvs.toml` to the server's TLS port, \
             usually {usual}."
        ),
        Settings::Program { .. } => format!(
            "Otherwise, the program must connect to the server's TLS port, usually {usual}."
        ),
        Settings::Command => {
            format!("Otherwise, you must connect to the server's TLS port, usually {usual}.")
        }
    }
}

/// The check that the address names a server of the `kind` expected.
fn which_server(settings: Settings<'_>, kind: &str) -> String {
    match settings {
        Settings::Block { block, address, .. }
        | Settings::BlockWithoutCaFile { block, address, .. } => format!(
            "Check that `[{block}] {address}` and `port` in this host's `nvs.toml` name a {kind} \
             server."
        ),
        Settings::Program { .. } => format!("Check that the program connects to a {kind} server."),
        Settings::Command => format!("Check that you connect to a {kind} server."),
    }
}

/// `", and this host's clock reads <when>"`, or nothing where the clock was not read.
fn clock(now: Option<SystemTime>) -> String {
    now.map_or_else(String::new, |now| {
        format!(", and this host's clock reads {}", when(now))
    })
}

/// `at` as `2026-11-01 at 00:00 UTC`. A time before 1970 reads as 1970.
fn when(at: SystemTime) -> String {
    let seconds = at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = civil(seconds / 86_400);
    let minutes = seconds % 86_400 / 60;
    format!(
        "{year:04}-{month:02}-{day:02} at {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

/// The year, month and day of `days` after 1970-01-01, by the proleptic Gregorian calendar
/// (Howard Hinnant's `civil_from_days`, for days that are not negative).
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A block with a CA file and a TLS mode.
    const BLOCK: Settings<'static> = Settings::Block {
        block: "mail.relay",
        address: "host",
        mode: Some("tls"),
    };
    /// A block with no CA file.
    const CACHE: Settings<'static> = Settings::BlockWithoutCaFile {
        block: "cache.shared",
        address: "url",
        pin: true,
    };
    /// A program's call that named no CAs and takes no client certificate.
    const PROGRAM: Settings<'static> = Settings::Program {
        own_ca: false,
        identity: false,
    };
    /// An HTTP call, which takes a client certificate and named no CAs.
    const CALL: Settings<'static> = Settings::Program {
        own_ca: false,
        identity: true,
    };

    /// Every message of [`every_cause`], for [`BLOCK`], [`CACHE`] and [`CALL`] in turn.
    const EXPECTED: &[&str] = &[
        "The server's certificate is signed by `CN=Corp Root CA`, a CA this host does not trust. If the server uses a private or company CA, set `[mail.relay] tls_ca_file` to a PEM file of that CA in this host's `nvs.toml`. You can also add the file to `[tls.client] roots`.",
        "The server's certificate is signed by `CN=Corp Root CA`, a CA this host does not trust. If the server uses a private or company CA, add a PEM file of that CA to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server's certificate is signed by `CN=Corp Root CA`, a CA this host does not trust. If the server uses a private or company CA, add a PEM file of that CA to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server's certificate is signed by a CA this host does not trust. If the server uses a private or company CA, set `[mail.relay] tls_ca_file` to a PEM file of that CA in this host's `nvs.toml`. You can also add the file to `[tls.client] roots`.",
        "The server's certificate is signed by a CA this host does not trust. If the server uses a private or company CA, add a PEM file of that CA to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server's certificate is signed by a CA this host does not trust. If the server uses a private or company CA, add a PEM file of that CA to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server sent a self-signed certificate for `CN=relay.example.com`. No CA signed it, so this host does not trust it. If you trust this server, set `[mail.relay] tls_pin` in this host's `nvs.toml` to the `sha256//` hash of its public key. The host must also be listed in `[capabilities.tls] pin`. Setting `[mail.relay] tls_ca_file` to the certificate's file also works.",
        "The server sent a self-signed certificate for `CN=relay.example.com`. No CA signed it, so this host does not trust it. If you trust this server, set `[cache.shared] tls_pin` in this host's `nvs.toml` to the `sha256//` hash of its public key. The host must also be listed in `[capabilities.tls] pin`. Adding the certificate's file to `[tls.client] roots` also works.",
        "The server sent a self-signed certificate for `CN=relay.example.com`. No CA signed it, so this host does not trust it. If you trust this server, the program can pass the `sha256//` hash of its public key in `tlsPin`. This host's `nvs.toml` must list the host in `[capabilities.tls] pin`. Adding the certificate's file to `[tls.client] roots` also works.",
        "The server sent only its own certificate, and this host does not trust its issuer `CN=Example Issuing CA`. A server usually also sends the intermediate CA certificate that links it to a trusted CA. The server's operator must configure the full certificate chain. A browser may still open the site, because browsers download the missing certificate themselves. If `CN=Example Issuing CA` is a private CA that signs server certificates directly, set `[mail.relay] tls_ca_file` to a PEM file of it in this host's `nvs.toml`. You can also add the file to `[tls.client] roots`.",
        "The server sent only its own certificate, and this host does not trust its issuer `CN=Example Issuing CA`. A server usually also sends the intermediate CA certificate that links it to a trusted CA. The server's operator must configure the full certificate chain. A browser may still open the site, because browsers download the missing certificate themselves. If `CN=Example Issuing CA` is a private CA that signs server certificates directly, add a PEM file of it to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server sent only its own certificate, and this host does not trust its issuer `CN=Example Issuing CA`. A server usually also sends the intermediate CA certificate that links it to a trusted CA. The server's operator must configure the full certificate chain. A browser may still open the site, because browsers download the missing certificate themselves. If `CN=Example Issuing CA` is a private CA that signs server certificates directly, add a PEM file of it to `[tls.client] roots` in this host's `nvs.toml`.",
        "The server's certificate is for `a.example.com`, `b.example.com`, and not for `relay.example.com`. Set `[mail.relay] host` in this host's `nvs.toml` to one of those names.",
        "The server's certificate is for `a.example.com`, `b.example.com`, and not for `relay.example.com`. Set `[cache.shared] url` in this host's `nvs.toml` to one of those names.",
        "The server's certificate is for `a.example.com`, `b.example.com`, and not for `relay.example.com`. The program must connect to one of those names.",
        "The server's certificate is not for `relay.example.com`. Set `[mail.relay] host` in this host's `nvs.toml` to a name the certificate is for.",
        "The server's certificate is not for `relay.example.com`. Set `[cache.shared] url` in this host's `nvs.toml` to a name the certificate is for.",
        "The server's certificate is not for `relay.example.com`. The program must connect to a name the certificate is for.",
        "The server's certificate expired on 2026-11-01 at 00:00 UTC, and this host's clock reads 2026-11-29 at 10:15 UTC. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate expired on 2026-11-01 at 00:00 UTC, and this host's clock reads 2026-11-29 at 10:15 UTC. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate expired on 2026-11-01 at 00:00 UTC, and this host's clock reads 2026-11-29 at 10:15 UTC. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate has expired. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate has expired. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate has expired. The server's operator must renew the certificate. If the clock of this host is wrong, the person who runs this host must correct it.",
        "The server's certificate is valid only from 2026-11-29 at 10:15 UTC, and this host's clock reads 2026-11-01 at 00:00 UTC. If the clock of this host is wrong, the person who runs this host must correct it. Otherwise, the server's operator must install a certificate that is valid now.",
        "The server's certificate is valid only from 2026-11-29 at 10:15 UTC, and this host's clock reads 2026-11-01 at 00:00 UTC. If the clock of this host is wrong, the person who runs this host must correct it. Otherwise, the server's operator must install a certificate that is valid now.",
        "The server's certificate is valid only from 2026-11-29 at 10:15 UTC, and this host's clock reads 2026-11-01 at 00:00 UTC. If the clock of this host is wrong, the person who runs this host must correct it. Otherwise, the server's operator must install a certificate that is valid now.",
        "The CA that issued the server's certificate has revoked it. The server's operator must install a new certificate.",
        "The CA that issued the server's certificate has revoked it. The server's operator must install a new certificate.",
        "The CA that issued the server's certificate has revoked it. The server's operator must install a new certificate.",
        "The signature on the server's certificate is not valid. The server's operator must install a valid certificate.",
        "The signature on the server's certificate is not valid. The server's operator must install a valid certificate.",
        "The signature on the server's certificate is not valid. The server's operator must install a valid certificate.",
        "The server's certificate is signed with an algorithm this host does not accept. The server's operator must install a valid certificate.",
        "The server's certificate is signed with an algorithm this host does not accept. The server's operator must install a valid certificate.",
        "The server's certificate is signed with an algorithm this host does not accept. The server's operator must install a valid certificate.",
        "The server's certificate cannot be read. The server's operator must install a valid certificate.",
        "The server's certificate cannot be read. The server's operator must install a valid certificate.",
        "The server's certificate cannot be read. The server's operator must install a valid certificate.",
        "The server's certificate is not allowed for a TLS server. The server's operator must install a valid certificate.",
        "The server's certificate is not allowed for a TLS server. The server's operator must install a valid certificate.",
        "The server's certificate is not allowed for a TLS server. The server's operator must install a valid certificate.",
        "The server's certificate has a critical extension this host does not know. The server's operator must install a valid certificate.",
        "The server's certificate has a critical extension this host does not know. The server's operator must install a valid certificate.",
        "The server's certificate has a critical extension this host does not know. The server's operator must install a valid certificate.",
        "The server's public key is `sha256//AbCd=`, and `[mail.relay] tls_pin` names a different key. If the server's operator changed the key, confirm the new value with them. Then set `[mail.relay] tls_pin` to it in this host's `nvs.toml`. Otherwise, another server is answering at this address.",
        "The server's public key is `sha256//AbCd=`, and `[cache.shared] tls_pin` names a different key. If the server's operator changed the key, confirm the new value with them. Then set `[cache.shared] tls_pin` to it in this host's `nvs.toml`. Otherwise, another server is answering at this address.",
        "The server's public key is `sha256//AbCd=`, and the call's `tlsPin` names a different key. If the server's operator changed the key, confirm the new value with them. Then the program must pass it in `tlsPin`. Otherwise, another server is answering at this address.",
        "Port 587 on `relay.example.com` answered with data that is not TLS. The port may expect plain text, or a command such as `STARTTLS` before TLS starts. This host's `nvs.toml` must name the server's TLS port in `[mail.relay]`. `[mail.relay] tls` must match what that port expects.",
        "Port 587 on `relay.example.com` answered with data that is not TLS. The port may expect plain text, or a command such as `STARTTLS` before TLS starts. This host's `nvs.toml` must name the server's TLS port in `[cache.shared]`.",
        "Port 587 on `relay.example.com` answered with data that is not TLS. The port may expect plain text, or a command such as `STARTTLS` before TLS starts. The program must connect to the port where this server expects TLS.",
        "Port 587 on `relay.example.com` closed the connection during the TLS handshake. The port may not expect TLS. This host's `nvs.toml` must name the server's TLS port in `[mail.relay]`. `[mail.relay] tls` must match what that port expects. If the port is right, the server may not accept this host's TLS versions or ciphers. The server's operator can find the reason in the server's log.",
        "Port 587 on `relay.example.com` closed the connection during the TLS handshake. The port may not expect TLS. This host's `nvs.toml` must name the server's TLS port in `[cache.shared]`. If the port is right, the server may not accept this host's TLS versions or ciphers. The server's operator can find the reason in the server's log.",
        "Port 587 on `relay.example.com` closed the connection during the TLS handshake. The port may not expect TLS. The program must connect to the port where this server expects TLS. If the port is right, the server may not accept this host's TLS versions or ciphers. The server's operator can find the reason in the server's log.",
        "Port 587 on `relay.example.com` did not finish the TLS handshake in time. A firewall may block the connection, or the port may not expect TLS. This host's `nvs.toml` must name the server's TLS port in `[mail.relay]`. `[mail.relay] tls` must match what that port expects.",
        "Port 587 on `relay.example.com` did not finish the TLS handshake in time. A firewall may block the connection, or the port may not expect TLS. This host's `nvs.toml` must name the server's TLS port in `[cache.shared]`.",
        "Port 587 on `relay.example.com` did not finish the TLS handshake in time. A firewall may block the connection, or the port may not expect TLS. The program must connect to the port where this server expects TLS.",
        "The server does not accept TLS 1.2 or 1.3, the versions this host offers. The server's operator must turn on TLS 1.2 or 1.3.",
        "The server does not accept TLS 1.2 or 1.3, the versions this host offers. The server's operator must turn on TLS 1.2 or 1.3.",
        "The server does not accept TLS 1.2 or 1.3, the versions this host offers. The server's operator must turn on TLS 1.2 or 1.3.",
        "The server does not accept TLS 1.3, and this host offers no older version. The server's operator can turn on TLS 1.3. Otherwise, this host's `nvs.toml` can set `[tls.client] min_version` to `1.2`. That setting applies to every connection.",
        "The server does not accept TLS 1.3, and this host offers no older version. The server's operator can turn on TLS 1.3. Otherwise, this host's `nvs.toml` can set `[tls.client] min_version` to `1.2`. That setting applies to every connection.",
        "The server does not accept TLS 1.3, and this host offers no older version. The server's operator can turn on TLS 1.3. Otherwise, this host's `nvs.toml` can set `[tls.client] min_version` to `1.2`. That setting applies to every connection.",
        "The server and this host have no cipher suite, key exchange or signature algorithm in common. The server's operator must turn on a modern cipher suite, such as one with AES-GCM or ChaCha20.",
        "The server and this host have no cipher suite, key exchange or signature algorithm in common. The server's operator must turn on a modern cipher suite, such as one with AES-GCM or ChaCha20.",
        "The server and this host have no cipher suite, key exchange or signature algorithm in common. The server's operator must turn on a modern cipher suite, such as one with AES-GCM or ChaCha20.",
        "The server asked for a client certificate, and this connection sent none. `[mail.relay]` has no setting for a client certificate. The server's operator must allow connections without one.",
        "The server asked for a client certificate, and this connection sent none. `[cache.shared]` has no setting for a client certificate. The server's operator must allow connections without one.",
        "The server asked for a client certificate, and this connection sent none. The program must pass a client certificate and its key in `identity`.",
        "This host did not expect this error: received corrupt message of type Handshake. The server's operator can look for the reason in the server's log.",
        "This host did not expect this error: received corrupt message of type Handshake. The server's operator can look for the reason in the server's log.",
        "This host did not expect this error: received corrupt message of type Handshake. The server's operator can look for the reason in the server's log.",
    ];

    /// `seconds` after 1970 as a time.
    fn at(seconds: u64) -> Option<SystemTime> {
        Some(UNIX_EPOCH + Duration::from_secs(seconds))
    }

    /// Every cause, with the values a test can check.
    fn every_cause() -> Vec<Diagnosis> {
        vec![
            Diagnosis::UntrustedCa {
                issuer: Some("CN=Corp Root CA".to_owned()),
            },
            Diagnosis::UntrustedCa { issuer: None },
            Diagnosis::SelfSigned {
                subject: "CN=relay.example.com".to_owned(),
            },
            Diagnosis::MissingIntermediate {
                issuer: "CN=Example Issuing CA".to_owned(),
            },
            Diagnosis::OtherName(vec!["a.example.com".to_owned(), "b.example.com".to_owned()]),
            Diagnosis::OtherName(Vec::new()),
            // 2026-11-01 00:00 UTC, and 2026-11-29 10:15 UTC.
            Diagnosis::Expired {
                not_after: at(1_793_491_200),
                now: at(1_795_947_300),
            },
            Diagnosis::Expired {
                not_after: None,
                now: None,
            },
            Diagnosis::NotYetValid {
                not_before: at(1_795_947_300),
                now: at(1_793_491_200),
            },
            Diagnosis::Revoked,
            Diagnosis::BadCertificate(Flaw::Signature),
            Diagnosis::BadCertificate(Flaw::Algorithm),
            Diagnosis::BadCertificate(Flaw::Encoding),
            Diagnosis::BadCertificate(Flaw::Purpose),
            Diagnosis::BadCertificate(Flaw::CriticalExtension),
            Diagnosis::PinMismatch {
                presented: "sha256//AbCd=".to_owned(),
            },
            Diagnosis::NotTls,
            Diagnosis::ClosedDuringHandshake,
            Diagnosis::TimedOut,
            Diagnosis::VersionNotAccepted { floor: "1.2" },
            Diagnosis::VersionNotAccepted { floor: "1.3" },
            Diagnosis::NoCommonCipher,
            Diagnosis::ClientCertificateRequired,
            Diagnosis::Other("received corrupt message of type Handshake.".to_owned()),
        ]
    }

    /// Each sentence of `text`, with every backticked name counted as one word.
    fn sentences(text: &str) -> Vec<String> {
        let mut plain = String::new();
        let mut quoted = false;
        for c in text.chars() {
            if c == '`' {
                if !quoted {
                    plain.push('N');
                }
                quoted = !quoted;
            } else if !quoted {
                plain.push(c);
            }
        }
        plain
            .split(". ")
            .map(|sentence| sentence.trim().to_owned())
            .filter(|sentence| !sentence.is_empty())
            .collect()
    }

    /// The faults § *Text an end user reads* names that a script can find in `text`.
    fn faults(text: &str) -> Vec<String> {
        let mut found = Vec::new();
        for sentence in sentences(text) {
            let words = sentence.split_whitespace().count();
            if words > 25 {
                found.push(format!("{words} words: {sentence}"));
            }
        }
        for dash in [" — ", " – ", " - "] {
            if text.contains(dash) {
                found.push(format!("a dash joins two sentences: {text}"));
            }
        }
        for word in ["refused", "refusal", "tls_verify", "rustls", "Diagnosis"] {
            if text.contains(word) {
                found.push(format!("names `{word}`: {text}"));
            }
        }
        if !text.ends_with('.') {
            found.push(format!("does not end a sentence: {text}"));
        }
        found
    }

    /// Every cause, against every kind of settings, keeps to the bounds a script can count and
    /// names who can fix it.
    #[test]
    fn tls_fix_every_cause_keeps_to_the_bounds_and_names_its_fixer() {
        let settings = [
            BLOCK,
            CACHE,
            CALL,
            PROGRAM,
            Settings::Program {
                own_ca: true,
                identity: false,
            },
            Settings::Block {
                block: "ldap.corp",
                address: "url",
                mode: None,
            },
            Settings::BlockWithoutCaFile {
                block: "mail.relay",
                address: "oauth_token_url",
                pin: false,
            },
            Settings::Command,
        ];
        // The messages are built by safe code alone, so Miri reads two kinds of settings.
        let kinds = if cfg!(miri) { 2 } else { settings.len() };
        let mut found = Vec::new();
        for diagnosis in every_cause() {
            for settings in settings.into_iter().take(kinds) {
                let said = format!(
                    "Core\\Mail::send: {}",
                    failure(&diagnosis, "relay.example.com", 587, settings)
                );
                found.extend(faults(&said));
                let fixer = [
                    "this host",
                    "This host",
                    "program",
                    "server's operator",
                    "You ",
                ];
                if !fixer.iter().any(|who| said.contains(who)) {
                    found.push(format!("names no fixer: {said}"));
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    /// The whole message for every cause, against a block, a block without a CA file and a
    /// program.
    #[test]
    fn tls_fix_every_cause_is_worded_for_every_settings() {
        let mut said = Vec::new();
        for diagnosis in every_cause() {
            for settings in [BLOCK, CACHE, CALL] {
                said.push(explain(&diagnosis, "relay.example.com", 587, settings));
            }
        }
        assert!(said.iter().eq(EXPECTED.iter()), "{said:#?}");
    }

    /// A call that named its own CAs is told to add the CA there, and never `roots`.
    #[test]
    fn tls_fix_a_call_with_its_own_cas_names_tls_ca() {
        let own = Settings::Program {
            own_ca: true,
            identity: true,
        };
        let said = explain(
            &Diagnosis::UntrustedCa { issuer: None },
            "a.example",
            443,
            own,
        );
        assert_eq!(
            said,
            "The server's certificate is signed by a CA this host does not trust. The program \
             named its own CAs with `tlsCa`, and that CA is not one of them. The program must add \
             the CA's certificate to `tlsCa`."
        );
    }

    /// A block with no TLS mode names its port alone, and a block whose `tls_pin` does not apply
    /// names `roots` alone for a self-signed certificate.
    #[test]
    fn tls_fix_a_block_without_a_mode_or_a_pin_names_what_it_has() {
        let ldap = Settings::Block {
            block: "ldap.corp",
            address: "url",
            mode: None,
        };
        assert_eq!(
            explain(&Diagnosis::NotTls, "dc.example.com", 636, ldap),
            "Port 636 on `dc.example.com` answered with data that is not TLS. The port may expect \
             plain text, or a command such as `STARTTLS` before TLS starts. This host's \
             `nvs.toml` must name the server's TLS port in `[ldap.corp]`."
        );
        let token = Settings::BlockWithoutCaFile {
            block: "mail.relay",
            address: "oauth_token_url",
            pin: false,
        };
        let said = explain(
            &Diagnosis::SelfSigned {
                subject: "CN=login.example.com".to_owned(),
            },
            "login.example.com",
            443,
            token,
        );
        assert!(
            !said.contains("tls_pin") && said.contains("`[tls.client] roots`"),
            "{said}"
        );
    }

    /// A command, such as `nvs package`, is never told to use an option only a program has.
    #[test]
    fn tls_fix_a_command_names_only_what_a_command_has() {
        for diagnosis in every_cause() {
            let said = explain(&diagnosis, "git.example.com", 443, Settings::Command);
            for option in ["tlsPin", "tlsCa", "identity", "The program"] {
                assert!(!said.contains(option), "{said}");
            }
        }
        assert_eq!(
            explain(
                &Diagnosis::SelfSigned {
                    subject: "CN=git.example.com".to_owned()
                },
                "git.example.com",
                443,
                Settings::Command
            ),
            "The server sent a self-signed certificate for `CN=git.example.com`. No CA signed \
             it, so this host does not trust it. If you trust this server, add the certificate's \
             file to `[tls.client] roots` in this host's `nvs.toml`."
        );
    }

    /// A certificate may have names of many kilobytes, and a message has the start of each.
    #[test]
    fn tls_fix_a_long_name_of_a_certificate_is_shown_by_its_start() {
        let long = "a".repeat(60 * 1024);
        for cause in [
            Diagnosis::UntrustedCa {
                issuer: Some(long.clone()),
            },
            Diagnosis::SelfSigned {
                subject: long.clone(),
            },
            Diagnosis::MissingIntermediate {
                issuer: long.clone(),
            },
            Diagnosis::OtherName(vec![long.clone(); 9]),
        ] {
            let said = explain(&cause, "a.example", 443, CALL);
            assert!(said.contains("aaaa…"), "{said}");
            assert!(said.len() < 8 * 1024, "{} bytes", said.len());
        }
    }

    /// An error no handshake diagnosed keeps its text, worded as a failure this host did not
    /// expect.
    #[test]
    fn tls_fix_an_undiagnosed_error_keeps_its_text() {
        let why = io::Error::other("the socket closed");
        assert_eq!(advice(&why, "a.example", 443, CALL), None);
        assert_eq!(
            handshake_failed("Core\\Ldap::open", "a.example", 636, &why, PROGRAM),
            "Core\\Ldap::open: the TLS connection to `a.example` failed. This host did not expect \
             this error: the socket closed. The server's operator can look for the reason in the \
             server's log."
        );
    }

    /// The calendar reads the days that start and end a leap year's February.
    #[test]
    fn tls_fix_dates_read_in_utc() {
        assert_eq!(when(UNIX_EPOCH), "1970-01-01 at 00:00 UTC");
        // 2024-02-29 23:59 UTC, and 2024-03-01 00:00 UTC.
        assert_eq!(
            when(UNIX_EPOCH + Duration::from_secs(1_709_251_140)),
            "2024-02-29 at 23:59 UTC"
        );
        assert_eq!(
            when(UNIX_EPOCH + Duration::from_secs(1_709_251_200)),
            "2024-03-01 at 00:00 UTC"
        );
    }

    /// Every directory and database server that did not start TLS names its fix, for a block and
    /// for a program. The drivers' own `no_tls_offered` tests check that each answer carries the
    /// [`Upgrade`] worded here. SMTP, IMAP and FTP are pinned whole against a test server.
    #[test]
    fn no_tls_offered_every_directory_and_database_names_its_fix() {
        let ldap = Settings::Block {
            block: "ldap.corp",
            address: "url",
            mode: None,
        };
        let db = Settings::Block {
            block: "db.main",
            address: "host",
            mode: None,
        };
        let reply = "LDAP result 2, `unsupported extended operation`".to_owned();
        let cases = [
            (
                Upgrade::Ldap {
                    reply: reply.clone(),
                },
                ldap,
            ),
            (Upgrade::Ldap { reply }, PROGRAM),
            (Upgrade::PostgresOff, db),
            (Upgrade::PostgresError, db),
            (Upgrade::PostgresByte(b'?'), PROGRAM),
            (
                Upgrade::MySql {
                    missing: vec!["TLS"],
                },
                db,
            ),
            (
                Upgrade::MySql {
                    missing: vec!["authentication plugins", "TLS"],
                },
                PROGRAM,
            ),
            (Upgrade::SqlServer { encryption: 0x02 }, db),
            (Upgrade::SqlServer { encryption: 0x00 }, PROGRAM),
        ];
        let said: Vec<String> = cases
            .into_iter()
            .map(|(upgrade, settings)| {
                explain(
                    &Diagnosis::NotOffered(upgrade),
                    "server.example.com",
                    389,
                    settings,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                "The server did not start TLS after the StartTLS request. It answered: LDAP result 2, `unsupported extended operation`. Set `[ldap.corp] url` in this host's `nvs.toml` to an `ldaps://` URL, usually on port 636. Otherwise, the server's operator must turn on StartTLS.",
                "The server did not start TLS after the StartTLS request. It answered: LDAP result 2, `unsupported extended operation`. The program can connect to an `ldaps://` URL, usually on port 636. Otherwise, the server's operator must turn on StartTLS.",
                "The server answered that it does not accept TLS. The server's operator must set `ssl = on` in the server's `postgresql.conf`. The settings `ssl_cert_file` and `ssl_key_file` name its certificate and key.",
                "The server answered the request for TLS with an error. A server that is not PostgreSQL does this, and so does a PostgreSQL server too old for TLS. Check that `[db.main] host` and `port` in this host's `nvs.toml` name a PostgreSQL server.",
                "The server answered the request for TLS with the byte `0x3f`. A PostgreSQL server answers `S` or `N`, so this port may belong to another kind of server. Check that the program connects to a PostgreSQL server.",
                "The server does not offer TLS. The server's operator must turn on TLS. In MySQL and in MariaDB, the server settings `ssl_cert` and `ssl_key` name its certificate and key.",
                "The server does not offer authentication plugins and TLS. This host needs all of them. The server's operator must turn on TLS. In MySQL and in MariaDB, the server settings `ssl_cert` and `ssl_key` name its certificate and key.",
                "The server answered that it does not support encryption. This host needs the whole connection encrypted. The server's operator must give the instance a certificate. Then they must set `Force Encryption` to `Yes` in SQL Server Configuration Manager.",
                "The server answered that it encrypts only the login. This host needs the whole connection encrypted. The server's operator must give the instance a certificate. Then they must set `Force Encryption` to `Yes` in SQL Server Configuration Manager.",
            ]
        );
    }
}
