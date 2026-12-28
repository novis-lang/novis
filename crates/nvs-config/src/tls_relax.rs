//! The TLS relaxation keys of every outbound client block, judged once the merge is done
//! (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
//!
//! Six kinds of block open an outbound TLS session: `[db.<name>]`, `[ldap.<name>]`,
//! `[mail.<name>]`, `[imap.<name>]`, an `ftps` `[file_transfer.<name>]` and `[cache.shared]`.
//! Each takes the same four keys beside its
//! `tls_ca_file`: `tls_pin`, `tls_verify_host`, `tls_verify` and `tls_min_version`. This module
//! checks each of them against the host the block connects to:
//!
//! - **A relaxation needs its host grant.** `tls_pin` needs `[capabilities.tls] pin`,
//!   `tls_verify_host = false` needs `any_name` and `tls_verify = false` needs `insecure`, each
//!   naming every host the block connects to. The grant asked is the global `[capabilities]`
//!   one, because a block is the deployment's and not one application's. `true` needs no grant.
//! - **A pin has the runtime's shape**, `sha256//` and the base64 of 32 bytes, restated from
//!   `nvs_host::tls`'s `pinned_key` because this crate sits below that one.
//! - **`tls_min_version` only tightens.** It is a spelling [`crate::http::tls_version`] knows,
//!   and never below `[tls.client] min_version`.
//! - **A key on a block that opens no TLS is read and never used**, and is refused as
//!   [`mod@crate::mail`] refuses such a word: a SQLite or socket `[db]` block, an `[ldap]` or
//!   `[mail]` block with `tls = "none"`, a mail `capture` block, an imap `directory` block, a
//!   `[file_transfer]` block that is not `ftps`, and a
//!   `[cache.shared]` that is not `rediss://`. A relaxation never turns plaintext on.
//!
//! **Why at boot:** the block and the grant are both static configuration, so the first
//! connection would learn nothing the merged tree does not already say. A reload resolves the
//! same way, so it is refused the same way. Nothing here reads a key at run time.
//!
//! Cost: one pass per tree at boot and at reload, and nothing per request.

use std::collections::BTreeMap;

use base64::Engine as _;
use nvs_diagnostics::{Diagnostic, code};

use crate::Cap;
use crate::resolve::{Origin, origin_note};
use crate::tree::{Config, Setting};

/// The four keys as one block wrote them.
#[derive(Clone, Copy)]
struct Keys<'a> {
    pin: Option<&'a Setting>,
    verify_host: Option<bool>,
    verify: Option<bool>,
    min_version: Option<&'a str>,
}

impl Keys<'_> {
    /// The first key written, by its name.
    fn first_written(&self) -> Option<&'static str> {
        [
            ("tls_pin", self.pin.is_some()),
            ("tls_verify_host", self.verify_host.is_some()),
            ("tls_verify", self.verify.is_some()),
            ("tls_min_version", self.min_version.is_some()),
        ]
        .into_iter()
        .find_map(|(key, set)| set.then_some(key))
    }
}

/// One block: the dotted prefix of its keys, the hosts it opens TLS to, and the four keys.
struct Block<'a> {
    /// `db.main`, `cache.shared`.
    prefix: String,
    /// The hosts it opens TLS to, or why it opens none.
    reach: Result<Vec<&'a str>, &'static str>,
    keys: Keys<'a>,
}

/// Every client block's TLS keys, asked of the merged tree.
///
/// # Errors
///
/// `E0601` for the first key on a block that opens no TLS, a `tls_min_version` that is not a
/// version or is below `[tls.client] min_version`, a `tls_pin` that is not a pin, or a relaxation
/// on a host its `[capabilities.tls]` grant does not list.
pub fn validate(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    let floor = crate::http::tls_version(crate::http::client_min_version(config)).unwrap_or(12);
    for block in blocks(config) {
        judge(config, &block, floor, origins)?;
    }
    Ok(())
}

fn blocks(config: &Config) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    for (name, db) in &config.db.blocks {
        let reach = match db.host.as_deref() {
            Some(host) if !host.starts_with(std::path::is_separator) => Ok(vec![host]),
            Some(_) => Err("A socket `host` connects without TLS."),
            None => Err("A SQLite block opens a file and no connection."),
        };
        out.push(Block {
            prefix: format!("db.{name}"),
            reach,
            keys: Keys {
                pin: db.tls_pin.as_ref(),
                verify_host: db.tls_verify_host,
                verify: db.tls_verify,
                min_version: db.tls_min_version.as_deref(),
            },
        });
    }
    for (name, ldap) in &config.ldap {
        let reach = if crate::ldap::tls_of(ldap) == crate::ldap::Tls::None {
            Err("A block with `tls = \"none\"` connects without TLS.")
        } else {
            Ok(crate::ldap::urls_of(ldap)
                .into_iter()
                .filter_map(url_host)
                .collect())
        };
        out.push(Block {
            prefix: format!("ldap.{name}"),
            reach,
            keys: Keys {
                pin: ldap.tls_pin.as_ref(),
                verify_host: ldap.tls_verify_host,
                verify: ldap.tls_verify,
                min_version: ldap.tls_min_version.as_deref(),
            },
        });
    }
    for (name, mail) in &config.mail {
        let credential =
            mail.user.is_some() || mail.password.is_some() || mail.password_file.is_some();
        let port = mail.port.unwrap_or(crate::defaults::MAIL_PORT);
        let reach = if mail.capture == Some(true) {
            Err("A capture block keeps its mail and opens no connection.")
        } else if crate::mail::tls_from(mail.tls.as_deref(), port, credential)
            == Some(crate::mail::Tls::None)
        {
            Err(
                "This block sends its mail without TLS. Its `tls` is `\"none\"`, or it is unset \
                 with no credential and not on port 465.",
            )
        } else {
            mail.host
                .as_deref()
                .map(|host| vec![host])
                .ok_or("A block with no `host` opens no connection.")
        };
        out.push(Block {
            prefix: format!("mail.{name}"),
            reach,
            keys: Keys {
                pin: mail.tls_pin.as_ref(),
                verify_host: mail.tls_verify_host,
                verify: mail.tls_verify,
                min_version: mail.tls_min_version.as_deref(),
            },
        });
    }
    for (name, imap) in &config.imap {
        let reach = if imap.directory.is_some() {
            Err("A directory block reads its folders from files and opens no connection.")
        } else {
            imap.host
                .as_deref()
                .map(|host| vec![host])
                .ok_or("A block with no `host` opens no connection.")
        };
        out.push(Block {
            prefix: format!("imap.{name}"),
            reach,
            keys: Keys {
                pin: imap.tls_pin.as_ref(),
                verify_host: imap.tls_verify_host,
                verify: imap.tls_verify,
                min_version: imap.tls_min_version.as_deref(),
            },
        });
    }
    for (name, block) in &config.file_transfer {
        let reach = match block.protocol.as_deref() {
            Some("ftps") => block
                .host
                .as_deref()
                .map(|host| vec![host])
                .ok_or("A block with no `host` opens no connection."),
            Some("sftp") => Err("An `sftp` block is secured by SSH and its host key, not by TLS."),
            Some("ftp") => Err("An `ftp` block opens no TLS session. Write `protocol = \"ftps\"`."),
            _ => Err("A block with no `protocol` opens no connection."),
        };
        out.push(Block {
            prefix: format!("file_transfer.{name}"),
            reach,
            keys: Keys {
                pin: block.tls_pin.as_ref(),
                verify_host: block.tls_verify_host,
                verify: block.tls_verify,
                min_version: block.tls_min_version.as_deref(),
            },
        });
    }
    if let Some(shared) = config
        .cache
        .as_ref()
        .and_then(|cache| cache.shared.as_ref())
    {
        let reach = shared
            .url
            .as_deref()
            .filter(|url| url.starts_with("rediss://"))
            .and_then(url_host)
            .map(|host| vec![host])
            .ok_or("Only a `rediss://` store is reached over TLS.");
        out.push(Block {
            prefix: "cache.shared".to_owned(),
            reach,
            keys: Keys {
                pin: shared.tls_pin.as_ref(),
                verify_host: shared.tls_verify_host,
                verify: shared.tls_verify,
                min_version: shared.tls_min_version.as_deref(),
            },
        });
    }
    out
}

fn judge(
    config: &Config,
    block: &Block<'_>,
    floor: u8,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let Some(first) = block.keys.first_written() else {
        return Ok(());
    };
    let prefix = &block.prefix;
    let hosts = match &block.reach {
        Ok(hosts) => hosts,
        Err(why) => {
            return Err(refusal(
                &format!("{prefix}.{first}"),
                format!("`[{prefix}]` opens no TLS connection and sets `{first}`"),
                &format!("{why} The key would never be read."),
                &format!("remove `{first}`"),
                origins,
            ));
        }
    };
    if let Some(written) = block.keys.min_version {
        min_version(prefix, written, floor, origins)?;
    }
    if let Some(pin) = block.keys.pin {
        pins(prefix, pin, origins)?;
    }
    let relaxed = [
        (block.keys.pin.is_some(), "tls_pin", Cap::TlsPin),
        (
            block.keys.verify_host == Some(false),
            "tls_verify_host",
            Cap::TlsAnyName,
        ),
        (
            block.keys.verify == Some(false),
            "tls_verify",
            Cap::TlsInsecure,
        ),
    ];
    for (written, key, cap) in relaxed {
        if !written {
            continue;
        }
        let ungranted = hosts.iter().find(|host| {
            !config
                .capabilities
                .as_ref()
                .is_some_and(|caps| caps.allows_host(cap, host))
        });
        if let Some(host) = ungranted {
            let grant = cap.name();
            let line = grant.strip_prefix("tls.").unwrap_or(grant);
            return Err(refusal(
                &format!("{prefix}.{key}"),
                format!("`{prefix}.{key}` needs the `{grant}` grant for `{host}`"),
                "A block may relax certificate checks only for a host that \
                 `[capabilities.tls]` lists.",
                &format!(
                    "add `{line} = [\"{host}\"]` under `[capabilities.tls]`, or remove `{key}`"
                ),
                origins,
            ));
        }
    }
    Ok(())
}

/// A `tls_min_version` the client speaks, and not below the process's floor.
fn min_version(
    prefix: &str,
    written: &str,
    floor: u8,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let key = format!("{prefix}.tls_min_version");
    match crate::http::tls_version(written) {
        None => Err(refusal(
            &key,
            format!("`{key} = \"{written}\"` is not a TLS version"),
            "The client speaks TLS 1.2 and 1.3 only.",
            "write `\"1.2\"` or `\"1.3\"`, or remove the key",
            origins,
        )),
        Some(version) if version < floor => Err(refusal(
            &key,
            format!("`{key} = \"{written}\"` is below `[tls.client] min_version`"),
            "A block may raise the TLS version floor. It may not lower it.",
            "write `\"1.3\"`, or remove the key",
            origins,
        )),
        Some(_) => Ok(()),
    }
}

/// A `tls_pin` that is one pin or a non-empty list of them, each of the runtime's shape.
fn pins(prefix: &str, pin: &Setting, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    let key = format!("{prefix}.tls_pin");
    let written: Vec<&str> = match pin {
        Setting::Text(one) => vec![one.as_str()],
        Setting::List(many) if !many.is_empty() => many.iter().map(String::as_str).collect(),
        _ => {
            return Err(refusal(
                &key,
                format!("`{key}` is not a pin or a list of pins"),
                "A pin is a string such as `\"sha256//...\"`. A list of them accepts any one.",
                "write one pin as a string, or a list of pins",
                origins,
            ));
        }
    };
    for spelled in written {
        if !is_pin(spelled) {
            return Err(refusal(
                &key,
                format!("`{spelled}` in `{key}` is not a public key pin"),
                "A pin is `sha256//` followed by the base64 of a SHA-256 hash, which is 32 bytes.",
                "write the pin the way `curl --pinnedpubkey` takes it",
                origins,
            ));
        }
    }
    Ok(())
}

/// Whether `spelled` is `sha256//` and the standard base64 of 32 bytes, `pinned_key`'s reading.
fn is_pin(spelled: &str) -> bool {
    spelled.strip_prefix("sha256//").is_some_and(|encoded| {
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .is_ok_and(|raw| raw.len() == 32)
    })
}

/// The host of `scheme://[user@]host[:port][/...]`, without the brackets of an IPv6 literal.
/// `None` for a URL with no host.
pub(crate) fn url_host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(literal) = authority.strip_prefix('[') {
        literal.split_once(']')?.0
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then_some(host)
}

fn refusal(
    key: &str,
    message: String,
    why: &str,
    help: &str,
    origins: &BTreeMap<String, Origin>,
) -> Diagnostic {
    Diagnostic::error(code::E_BAD_DIRECTIVE, message)
        .with_note(format!("{why}{}", origin_note(origins.get(key))))
        .with_help(help.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host comes out of every URL shape a block may write.
    #[test]
    fn a_url_s_host() {
        assert_eq!(
            url_host("ldaps://dc1.example.test"),
            Some("dc1.example.test")
        );
        assert_eq!(
            url_host("ldap://dc1.example.test:389/"),
            Some("dc1.example.test")
        );
        assert_eq!(
            url_host("rediss://user@cache.example.com:6380/0"),
            Some("cache.example.com")
        );
        assert_eq!(url_host("rediss://[::1]:6380"), Some("::1"));
        assert_eq!(url_host("rediss://"), None);
    }

    /// A pin is `sha256//` and 32 bytes of standard base64.
    #[test]
    fn a_pin_s_shape() {
        let good = format!(
            "sha256//{}",
            base64::engine::general_purpose::STANDARD.encode([7u8; 32])
        );
        assert!(is_pin(&good));
        assert!(!is_pin(&good.replace("sha256//", "sha1//")));
        assert!(!is_pin("sha256//AAAA"));
        assert!(!is_pin("sha256//not base64!"));
    }
}
