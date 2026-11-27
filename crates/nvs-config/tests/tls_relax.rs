//! The TLS relaxation keys of every outbound client block
//! (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`), as the boot reads them: each
//! relaxation boots under its `[capabilities.tls]` host grant and is refused without it, `true`
//! needs no grant, a pin has the runtime's shape, `tls_min_version` only tightens, and a key on a
//! block that opens no TLS is refused.

use std::collections::BTreeMap;

use nvs_config::Config;
use nvs_config::tls_relax::validate;
use nvs_diagnostics::{Diagnostic, SourceMap, code};

/// The tree `text` parses to, panicking with the refusal's message when it does not.
fn config(text: &str) -> Config {
    let mut sources = SourceMap::new();
    let (_, parsed) = nvs_config::file::parse::<Config>(&mut sources, "nvs.toml", text);
    parsed.unwrap_or_else(|err| panic!("{text}\n-- refused: {}", err.message))
}

/// The refusal [`validate`] gives `text`, panicking when it accepts it.
fn refusal(text: &str) -> Diagnostic {
    let err = validate(&config(text), &BTreeMap::new())
        .err()
        .unwrap_or_else(|| panic!("{text}\n-- was accepted, and should not have been"));
    assert_eq!(err.code, Some(code::E_BAD_DIRECTIVE), "{text}");
    err
}

fn accepted(text: &str) {
    validate(&config(text), &BTreeMap::new())
        .unwrap_or_else(|err| panic!("{text}\n-- refused: {}", err.message));
}

/// A well-formed pin: `sha256//` and the base64 of 32 bytes.
const PIN: &str = "sha256//o3mm9u6vuaVeN4wRgDTidR5oL6ufLTCrE9ISVYbOGUc=";

/// Each client block, by the prefix of its keys, connecting over TLS to `db.example.com`.
const BLOCKS: &[(&str, &str)] = &[
    (
        "db.main",
        "[db.main]\ndriver = \"postgres\"\nhost = \"db.example.com\"\n",
    ),
    (
        "ldap.corp",
        "[ldap.corp]\nurl = \"ldaps://db.example.com:636\"\n",
    ),
    (
        "mail.relay",
        "[mail.relay]\nhost = \"db.example.com\"\nport = 465\nfrom = \"app@example.com\"\n",
    ),
    ("imap.inbox", "[imap.inbox]\nhost = \"db.example.com\"\n"),
    (
        "cache.shared",
        "[cache.shared]\nurl = \"rediss://db.example.com:6380\"\n",
    ),
];

/// The three relaxations: the line, its key, and the grant key and name it needs.
fn relaxations() -> [(String, &'static str, &'static str, &'static str); 3] {
    [
        (
            format!("tls_pin = \"{PIN}\"\n"),
            "tls_pin",
            "pin",
            "tls.pin",
        ),
        (
            "tls_verify_host = false\n".to_owned(),
            "tls_verify_host",
            "any_name",
            "tls.any_name",
        ),
        (
            "tls_verify = false\n".to_owned(),
            "tls_verify",
            "insecure",
            "tls.insecure",
        ),
    ]
}

/// Every relaxation on every block boots with its grant for the block's host, and is refused
/// without one, or with one for another host, naming the key and the grant.
#[test]
fn every_relaxation_on_every_block_needs_its_host_grant() {
    let mut cases = 0;
    for (prefix, block) in BLOCKS {
        for (line, key, grant_key, grant) in relaxations() {
            let written = format!("{block}{line}");
            accepted(&format!(
                "{written}[capabilities.tls]\n{grant_key} = [\"db.example.com\"]\n"
            ));
            for ungranted in [
                written.clone(),
                format!("{written}[capabilities.tls]\n{grant_key} = [\"other.example.com\"]\n"),
            ] {
                let err = refusal(&ungranted);
                assert!(
                    err.message.contains(&format!("`{prefix}.{key}`"))
                        && err.message.contains(grant),
                    "{ungranted}\n-- {}",
                    err.message
                );
                let help = format!("{grant_key} = [\"db.example.com\"]");
                assert!(
                    err.notes.iter().any(|line| line.contains(&help)),
                    "{ungranted}\n-- {:?}",
                    err.notes
                );
            }
            cases += 1;
        }
    }
    assert_eq!(cases, BLOCKS.len() * 3);
}

/// `true` for either verify key changes nothing, so it needs no grant. A list of pins boots
/// under the grant as one pin does.
#[test]
fn true_and_a_pin_list_boot() {
    for (_, block) in BLOCKS {
        accepted(&format!(
            "{block}tls_verify = true\ntls_verify_host = true\n"
        ));
        accepted(&format!(
            "{block}tls_pin = [\"{PIN}\", \"{PIN}\"]\n[capabilities.tls]\npin = [\"db.example.com\"]\n"
        ));
    }
}

/// A pin of any other shape is refused, quoting the value, even under its grant.
#[test]
fn a_malformed_pin_is_refused() {
    let (_, block) = BLOCKS[0];
    for bad in [
        "sha1//o3mm9u6vuaVeN4wRgDTidR5oL6ufLTCrE9ISVYbOGUc=",
        "sha256//AAAA",
        "sha256//!!",
    ] {
        let err = refusal(&format!(
            "{block}tls_pin = \"{bad}\"\n[capabilities.tls]\npin = [\"db.example.com\"]\n"
        ));
        assert!(err.message.contains(bad), "{}", err.message);
    }
    for shape in ["tls_pin = []\n", "tls_pin = true\n", "tls_pin = 3\n"] {
        let err = refusal(&format!(
            "{block}{shape}[capabilities.tls]\npin = [\"db.example.com\"]\n"
        ));
        assert!(err.message.contains("db.main.tls_pin"), "{}", err.message);
    }
}

/// `tls_min_version` is `1.2` or `1.3`, and never below `[tls.client] min_version`.
#[test]
fn tls_min_version_only_tightens() {
    for (prefix, block) in BLOCKS {
        accepted(&format!("{block}tls_min_version = \"1.2\"\n"));
        accepted(&format!(
            "{block}tls_min_version = \"1.3\"\n[tls.client]\nmin_version = \"1.3\"\n"
        ));
        let err = refusal(&format!("{block}tls_min_version = \"1.1\"\n"));
        assert!(
            err.message.contains(&format!("{prefix}.tls_min_version")),
            "{}",
            err.message
        );
        let err = refusal(&format!(
            "{block}tls_min_version = \"1.2\"\n[tls.client]\nmin_version = \"1.3\"\n"
        ));
        assert!(
            err.message.contains("[tls.client] min_version"),
            "{}",
            err.message
        );
    }
}

/// A key on a block that opens no TLS would never be read, so it is refused even when its grant
/// is written: a relaxation never turns plaintext on.
#[test]
fn a_key_on_a_block_with_no_tls_is_refused() {
    let grants = "[capabilities.tls]\ninsecure = [\"db.example.com\"]\n";
    for (block, prefix) in [
        (
            "[db.main]\ndriver = \"sqlite\"\npath = \"app.sqlite\"\n",
            "db.main",
        ),
        (
            "[db.main]\ndriver = \"postgres\"\nhost = \"/run/pg.sock\"\n",
            "db.main",
        ),
        (
            "[mail.relay]\nhost = \"db.example.com\"\ntls = \"none\"\n",
            "mail.relay",
        ),
        (
            "[mail.dev]\ncapture = true\nfrom = \"app@example.com\"\n",
            "mail.dev",
        ),
        (
            "[ldap.corp]\nurl = \"ldap://db.example.com\"\ntls = \"none\"\n",
            "ldap.corp",
        ),
        ("[imap.local]\ndirectory = \"mail\"\n", "imap.local"),
        (
            "[cache.shared]\nurl = \"redis://db.example.com\"\n",
            "cache.shared",
        ),
        (
            "[cache.shared]\nurl = \"unix:/run/redis.sock\"\n",
            "cache.shared",
        ),
    ] {
        let err = refusal(&format!("{block}tls_verify = false\n{grants}"));
        assert!(
            err.message
                .contains(&format!("`[{prefix}]` opens no TLS connection")),
            "{block}\n-- {}",
            err.message
        );
        refusal(&format!("{block}tls_min_version = \"1.3\"\n"));
    }
}

/// Every URL of an `[ldap]` block is a host the grant must name.
#[test]
fn every_ldap_url_needs_the_grant() {
    let block = "[ldap.corp]\nurl = [\"ldaps://dc1.example.test\", \"ldaps://dc2.example.test\"]\n\
                 tls_verify = false\n";
    accepted(&format!(
        "{block}[capabilities.tls]\ninsecure = [\"dc1.example.test\", \"dc2.example.test\"]\n"
    ));
    let err = refusal(&format!(
        "{block}[capabilities.tls]\ninsecure = [\"dc1.example.test\"]\n"
    ));
    assert!(err.message.contains("dc2.example.test"), "{}", err.message);
}
