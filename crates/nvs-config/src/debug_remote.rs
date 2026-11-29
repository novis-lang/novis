//! `[debug.remote]` and `[[debug.server]]`: who may reach a server's debug service from another
//! machine, and the servers a developer's own `nvs debug` reaches
//! (`rule:testing/a-server-is-reached-by-listed-keys-only`,
//! `rule:testing/the-project-lists-its-debug-servers`, `rule:testing/a-capture-is-armed-for-a-window`).
//!
//! **Every value is checked where it is written** ([`validate`]), over the merged tree, so the
//! listener, the client and the capture never meet a key they cannot read. A key that is not
//! `ed25519:` and 32 bytes of base64, a fingerprint that is not `sha256:` and 32 bytes, an `allow`
//! name outside [`ALLOW`], a `max_window` that is not a duration, and two entries with one name
//! each stop the start, with the file they are written in.
//!
//! **A `[debug.remote]` block without `listen` stops the start**, unless it sets no key at all: the
//! shipped file writes the header live, and an empty header is no block. The remote listener has no
//! default port, so the error names the one choice: a port the operator picks.
//!
//! **There is no `listen = "app"`.** The application server never ends TLS
//! (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`), so it has no TLS port to share.
//! A host that exposes only 443 has a proxy there. The developer's client offers the ALPN protocol
//! [`ALPN`], and the proxy routes that connection to `listen` without ending its TLS, so the key
//! and the pinned fingerprint still meet end to end. A `"app"` is refused like any other value
//! that is not an address, and the help names that route.
//!
//! **One spelling of a key and of a fingerprint.** [`public_key`] and [`fingerprint`] read them, and
//! [`spell_key`] and [`spell_fingerprint`] write them, so `nvs debug key`, `nvs debug fingerprint`,
//! the listener and the client agree on the text a team commits.
//!
//! Cost: one pass over the block and the list at boot and at reload, and one base64 decode per key
//! and per fingerprint. Nothing per request.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nvs_diagnostics::{Diagnostic, code};

use crate::resolve::{Origin, origin_note};
use crate::tree::{Config, DebugRemote, DebugServer};
use crate::value::{Quantity, Unit};

/// What a capture may record, the whole of what `[debug.remote] allow` may name.
pub const ALLOW: [&str; 5] = ["requests", "headers", "bodies", "dumps", "queries"];

/// The ALPN protocol a developer's client offers. A proxy that shares port 443 with the
/// application routes a connection that offers it to `[debug.remote] listen`, and keeps its TLS.
pub const ALPN: &[u8] = b"nvs-debug/1";

/// What a public key's text starts with.
pub const KEY_PREFIX: &str = "ed25519:";

/// What a fingerprint's text starts with.
pub const FINGERPRINT_PREFIX: &str = "sha256:";

/// The 32 bytes of an Ed25519 public key written `ed25519:<base64>`.
///
/// # Errors
///
/// What is wrong, as a clause completing "the key is not a public key: …".
pub fn public_key(spelled: &str) -> Result<[u8; 32], String> {
    decode(spelled, KEY_PREFIX, "an Ed25519 public key")
}

/// The 32 bytes of a SHA-256 hash written `sha256:<base64>`.
///
/// # Errors
///
/// What is wrong, as [`public_key`] says it.
pub fn fingerprint(spelled: &str) -> Result<[u8; 32], String> {
    decode(spelled, FINGERPRINT_PREFIX, "a SHA-256 hash")
}

/// `key` as `[debug.remote] keys` writes it.
#[must_use]
pub fn spell_key(key: &[u8; 32]) -> String {
    format!("{KEY_PREFIX}{}", STANDARD.encode(key))
}

/// `hash` as `[[debug.server]] fingerprint` writes it.
#[must_use]
pub fn spell_fingerprint(hash: &[u8; 32]) -> String {
    format!("{FINGERPRINT_PREFIX}{}", STANDARD.encode(hash))
}

fn decode(spelled: &str, prefix: &str, what: &str) -> Result<[u8; 32], String> {
    let Some(encoded) = spelled.strip_prefix(prefix) else {
        return Err(format!("it must start with `{prefix}`"));
    };
    let raw = STANDARD
        .decode(encoded)
        .map_err(|err| format!("the text after `{prefix}` is not base64: {err}"))?;
    let len = raw.len();
    raw.try_into()
        .map_err(|_| format!("{what} is 32 bytes, and this one is {len}"))
}

/// The merged tree's `[debug.remote]` and `[[debug.server]]`.
///
/// # Errors
///
/// `E0601`, the code a directive with an invalid value gets, for the first value that is wrong.
pub fn validate(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    let Some(debug) = &config.debug else {
        return Ok(());
    };
    if let Some(remote) = &debug.remote {
        validate_remote(remote, origins)?;
    }
    validate_servers(&debug.server, origins)
}

/// Whether `remote` sets any key. A block that sets none is no block.
#[must_use]
pub fn written(remote: &DebugRemote) -> bool {
    remote.listen.is_some()
        || !remote.keys.is_empty()
        || remote.allow.is_some()
        || remote.max_window.is_some()
}

fn validate_remote(
    remote: &DebugRemote,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    if !written(remote) {
        return Ok(());
    }
    let block_note = || {
        origin_note(first(
            origins,
            &[
                "debug.remote.keys",
                "debug.remote.allow",
                "debug.remote.max_window",
            ],
        ))
    };
    match remote.listen.as_deref() {
        None => {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                "`[debug.remote]` has no `listen`".to_string(),
            )
            .with_note(format!(
                "the remote debug service has no default port{}",
                block_note()
            ))
            .with_help("write `listen = \"0.0.0.0:<port>\"` with a port you choose".to_string()));
        }
        Some(listen) => {
            let port = listen.parse::<SocketAddr>().ok().map(|addr| addr.port());
            if port.is_none_or(|port| port == 0) {
                return Err(Diagnostic::error(
                    code::E_BAD_DIRECTIVE,
                    format!(
                        "`[debug.remote] listen` is `{listen}`, which is not an address with a port"
                    ),
                )
                .with_note(format!(
                    "the value is an IP address and a port that is not 0{}",
                    origin_note(origins.get("debug.remote.listen"))
                ))
                .with_help(
                    "write an address such as `\"0.0.0.0:7443\"`. To share port 443 with the \
                     application, your proxy can send each connection that offers the protocol \
                     `nvs-debug/1` to this address without decrypting it"
                        .to_string(),
                ));
            }
        }
    }
    let mut names = BTreeSet::new();
    let mut keys = BTreeMap::new();
    for (index, entry) in remote.keys.iter().enumerate() {
        let note = |field: &str| {
            origin_note(first(
                origins,
                &[
                    &format!("debug.remote.keys.{index}.{field}"),
                    "debug.remote.keys",
                ],
            ))
        };
        let Some(name) = entry.name.as_deref().filter(|name| !name.trim().is_empty()) else {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("entry {} of `[debug.remote] keys` has no `name`", index + 1),
            )
            .with_note(format!(
                "the log names each connection by its key's name{}",
                note("name")
            ))
            .with_help("write `name = \"...\"`, such as the developer's name".to_string()));
        };
        let Some(spelled) = entry.key.as_deref() else {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("the key `{name}` in `[debug.remote] keys` has no `key`"),
            )
            .with_note(format!("each entry needs a public key{}", note("key")))
            .with_help(
                "write the line that `nvs debug key` prints on the developer's machine".to_string(),
            ));
        };
        let raw = public_key(spelled).map_err(|why| {
            Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("the key `{name}` in `[debug.remote] keys` is not a public key"),
            )
            .with_note(format!("{why}{}", note("key")))
            .with_help("copy the `ed25519:...` value that `nvs debug key` prints".to_string())
        })?;
        if !names.insert(name) {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("`[debug.remote] keys` has two keys with the name `{name}`"),
            )
            .with_note(format!(
                "the log names each connection by its key's name, so each name is used once{}",
                note("name")
            ))
            .with_help("give each developer's key its own name".to_string()));
        }
        if let Some(other) = keys.insert(raw, name) {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!(
                    "`[debug.remote] keys` has the same key under the names `{other}` and `{name}`"
                ),
            )
            .with_note(format!(
                "the log names each connection by its key's name, so each key is listed once{}",
                note("key")
            ))
            .with_help("remove one of the two entries".to_string()));
        }
    }
    if let Some(allow) = &remote.allow
        && let Some(unknown) = allow.iter().find(|name| !ALLOW.contains(&name.as_str()))
    {
        return Err(Diagnostic::error(
            code::E_BAD_DIRECTIVE,
            format!("`[debug.remote] allow` names `{unknown}`, which a capture cannot record"),
        )
        .with_note(format!(
            "the names are `requests`, `headers`, `bodies`, `dumps` and `queries`{}",
            origin_note(origins.get("debug.remote.allow"))
        ))
        .with_help("remove the name from the list".to_string()));
    }
    if let Some(window) = &remote.max_window {
        let key = "debug.remote.max_window";
        match Quantity::parse(key, Unit::Duration, window) {
            Ok(Quantity::Nanos(nanos)) if nanos > 0 => {}
            Ok(_) => {
                return Err(Diagnostic::error(
                    code::E_BAD_DIRECTIVE,
                    "`[debug.remote] max_window` must be a duration longer than 0".to_string(),
                )
                .with_note(format!(
                    "a capture ends on its own, so its longest window has a limit{}",
                    origin_note(origins.get(key))
                ))
                .with_help("write a duration such as `\"15m\"`".to_string()));
            }
            Err(invalid) => return Err(invalid.diagnostic(origins.get(key))),
        }
    }
    Ok(())
}

fn validate_servers(
    servers: &[DebugServer],
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let mut names = BTreeSet::new();
    for (index, server) in servers.iter().enumerate() {
        let note = |field: &str| {
            origin_note(first(
                origins,
                &[&format!("debug.server.{index}.{field}"), "debug.server"],
            ))
        };
        let Some(name) = server
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        else {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("`[[debug.server]]` entry {} has no `name`", index + 1),
            )
            .with_note(format!(
                "the viewer lists each server by its name{}",
                note("name")
            ))
            .with_help("write `name = \"...\"`, such as `\"production\"`".to_string()));
        };
        if !names.insert(name) {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("two `[[debug.server]]` entries have the name `{name}`"),
            )
            .with_note(format!(
                "the viewer lists each server by its name{}",
                note("name")
            ))
            .with_help("give each server its own name".to_string()));
        }
        let address = server.address.as_deref().unwrap_or_default();
        let port = address
            .rsplit_once(':')
            .filter(|(host, _)| !host.is_empty())
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .filter(|port| *port != 0);
        if port.is_none() {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                if server.address.is_none() {
                    format!("the `[[debug.server]]` entry `{name}` has no `address`")
                } else {
                    format!("the `[[debug.server]]` entry `{name}` has the address `{address}`, which has no port")
                },
            )
            .with_note(format!("the address is a host name and a port{}", note("address")))
            .with_help(
                "write the host and the port of the server's `[debug.remote] listen`, such as \
                 `\"debug.example.com:7443\"`"
                    .to_string(),
            ));
        }
        if let Some(spelled) = server.fingerprint.as_deref()
            && let Err(why) = fingerprint(spelled)
        {
            return Err(Diagnostic::error(
                code::E_BAD_DIRECTIVE,
                format!("the `[[debug.server]]` entry `{name}` has a `fingerprint` that is not a fingerprint"),
            )
            .with_note(format!("{why}{}", note("fingerprint")))
            .with_help("copy the line that `nvs debug fingerprint` prints on the server".to_string()));
        }
    }
    Ok(())
}

/// The origin of the first key of `keys` the merge recorded.
fn first<'a>(origins: &'a BTreeMap<String, Origin>, keys: &[&str]) -> Option<&'a Origin> {
    keys.iter().find_map(|key| origins.get(*key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(text: &str) -> Config {
        toml::from_str(text).expect("the fixture parses")
    }

    fn check(text: &str) -> Result<(), Diagnostic> {
        validate(&tree(text), &BTreeMap::new())
    }

    const KEY_A: &str = "ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    const KEY_B: &str = "ed25519:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";

    fn refused(text: &str, needle: &str) {
        let refused = check(text).expect_err(text);
        let all = format!("{} {:?}", refused.message, refused.notes);
        assert!(all.contains(needle), "`{needle}` is not in: {all}");
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_accepts_a_complete_block_and_list() {
        let text = format!(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nallow = [\"requests\", \"bodies\"]\n\
             max_window = \"30m\"\nkeys = [{{ name = \"ana\", key = \"{KEY_A}\" }}, \
             {{ name = \"ben\", key = \"{KEY_B}\" }}]\n\
             [[debug.server]]\nname = \"production\"\naddress = \"debug.example.com:7443\"\n\
             group = \"web\"\nfingerprint = \"sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n"
        );
        check(&text).expect("a complete block is accepted");
        check("[debug.remote]\n").expect("an empty header is no block");
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_without_listen_names_a_port_to_choose() {
        let text = format!("[debug.remote]\nkeys = [{{ name = \"ana\", key = \"{KEY_A}\" }}]\n");
        let error = check(&text).expect_err("no listen");
        assert!(error.message.contains("no `listen`"), "{}", error.message);
        let help = format!("{:?}", error.notes);
        assert!(help.contains("port you choose"), "{help}");
        assert!(!help.contains("app"), "{help}");
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:0\"\n",
            "not an address with a port",
        );
        refused(
            "[debug.remote]\nlisten = \"debug\"\n",
            "not an address with a port",
        );
    }

    /// The application server ends no TLS, so `"app"` is no port to share. The help names the
    /// route a proxy on 443 takes: the ALPN protocol the client offers.
    // covers: directive:debug.remote
    #[test]
    fn debug_alpn_route_listen_app_is_refused_and_the_help_names_the_protocol() {
        let error = check("[debug.remote]\nlisten = \"app\"\n").expect_err("`app` is no address");
        assert!(
            error.message.contains("not an address with a port"),
            "{}",
            error.message
        );
        let help = format!("{:?}", error.notes);
        let protocol = std::str::from_utf8(ALPN).expect("the protocol is ASCII");
        assert!(help.contains(&format!("`{protocol}`")), "{help}");
        assert!(help.contains("443"), "{help}");
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_refuses_a_malformed_key() {
        let block = |key: &str| {
            format!(
                "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nkeys = [{{ name = \"ana\", key = \"{key}\" }}]\n"
            )
        };
        refused(&block("ssh-ed25519 AAAA"), "must start with `ed25519:`");
        refused(&block("ed25519:not base64!"), "not base64");
        refused(&block("ed25519:AAAA"), "32 bytes, and this one is 3");
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nkeys = [{ name = \"ana\" }]\n",
            "has no `key`",
        );
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_refuses_two_keys_with_one_name_and_one_key_under_two_names() {
        let two = format!(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nkeys = [{{ name = \"ana\", key = \"{KEY_A}\" }}, \
             {{ name = \"ana\", key = \"{KEY_B}\" }}]\n"
        );
        refused(&two, "two keys with the name `ana`");
        let same = format!(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nkeys = [{{ name = \"ana\", key = \"{KEY_A}\" }}, \
             {{ name = \"ben\", key = \"{KEY_A}\" }}]\n"
        );
        refused(&same, "the same key under the names `ana` and `ben`");
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_refuses_an_allow_name_outside_the_five_and_a_bad_window() {
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nallow = [\"requests\", \"cookies\"]\n",
            "`cookies`",
        );
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nmax_window = \"0s\"\n",
            "longer than 0",
        );
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nmax_window = false\n",
            "longer than 0",
        );
        refused(
            "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nmax_window = \"soon\"\n",
            "max_window",
        );
    }

    // covers: directive:debug.server
    #[test]
    fn debug_remote_config_refuses_a_malformed_server_entry() {
        refused(
            "[[debug.server]]\nname = \"prod\"\naddress = \"debug.example.com:7443\"\n\
             fingerprint = \"sha256:AAAA\"\n",
            "32 bytes",
        );
        refused(
            "[[debug.server]]\nname = \"prod\"\naddress = \"debug.example.com:7443\"\n\
             fingerprint = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n",
            "must start with `sha256:`",
        );
        refused(
            "[[debug.server]]\nname = \"prod\"\naddress = \"debug.example.com\"\n",
            "has no port",
        );
        refused("[[debug.server]]\nname = \"prod\"\n", "has no `address`");
        refused("[[debug.server]]\naddress = \"a:1\"\n", "has no `name`");
        refused(
            "[[debug.server]]\nname = \"prod\"\naddress = \"a:1\"\n\
             [[debug.server]]\nname = \"prod\"\naddress = \"b:1\"\n",
            "two `[[debug.server]]` entries have the name `prod`",
        );
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_spells_a_key_and_a_fingerprint_the_way_it_reads_them() {
        let raw = [7u8; 32];
        assert_eq!(public_key(&spell_key(&raw)), Ok(raw));
        assert_eq!(fingerprint(&spell_fingerprint(&raw)), Ok(raw));
    }
}
