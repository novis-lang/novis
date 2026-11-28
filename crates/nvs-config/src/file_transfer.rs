//! The `[file_transfer.<name>]` blocks of `rule:core-classes/file-transfer`, judged once the merge
//! is done: the `protocol` and `tls` words, the credential, the host key an `sftp` block trusts,
//! the `root`, and the `directory` a block reads in place of a server.
//!
//! **A password never crosses the network in the clear.** `protocol` is `sftp`, `ftps` or `ftp`,
//! and plain `ftp` signs in as `anonymous` alone, so a `password` or `password_file` beside it does
//! not boot. This is `rule:core-classes/mail-transport`'s rule for SMTP. `ftps` is the TLS word, and
//! its `tls` key says only how TLS starts: `explicit` (`AUTH TLS`, the default, port 21) or
//! `implicit` (port 990). There is no `tls = "none"`, because `protocol = "ftp"` already says that,
//! and one setting with two spellings is what `rule:core-api/shape-rules` R17 forbids.
//!
//! **An `sftp` block trusts the host key the operator wrote, and nothing else.** It names one or
//! more `SHA256:` fingerprints in `host_key`, or an OpenSSH `known_hosts_file`, and a block with
//! neither does not boot: there is no trust on first use, because the first connection is the one
//! an attacker in the middle answers. The `known_hosts` file is read at boot and at reload, and one
//! with no usable line for the block's host does not boot. [`known_hosts_for`] is its parser, and
//! the SSH client reads the same file through it.
//!
//! **A key that would be read and never used is refused**, as an `[imap]` block's is: an SSH key
//! or host key on an FTP block, `tls` or `tls_ca_file` on an `sftp` or `ftp` block, and every key
//! only a connection reads beside `directory`. [`crate::tls_relax`] refuses the four TLS
//! relaxations on a block that is not `ftps`.
//!
//! An empty block boots, so the shipped default file can show one. `open` throws for it.
//!
//! `tls_ca_file`, `key_file` and `known_hosts_file` are resolved and trust-checked by
//! [`canonicalize`] on `[db.<name>] tls_ca_file`'s footing, since whoever can write one chooses
//! which server the credential goes to. The `directory` is made absolute against the file that
//! wrote it, as a `[storage.<name>] root` is. Cost: one pass per tree at boot and at reload, one
//! read of each key and `known_hosts` file, and nothing per request.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use nvs_diagnostics::{Diagnostic, code};

use crate::db::PoolBounds;
use crate::resolve::{Files, Origin, origin_note};
use crate::tree::{Config, FileTransferBlock, Setting};

/// The bounds an unwritten `[file_transfer.<name>.pool]` key takes, which are a mail block's:
/// a file server limits the sessions one client may hold, as a relay does.
pub const POOL_DEFAULTS: PoolBounds = crate::mail::POOL_DEFAULTS;

/// The host key algorithms a `known_hosts` line may name and the SSH client verifies. `ssh-rsa`
/// is the key type: its signatures are `rsa-sha2-256` or `rsa-sha2-512`, never SHA-1.
pub const HOST_KEY_TYPES: [&str; 4] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ssh-rsa",
];

/// How TLS starts on an `ftps` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtpsTls {
    /// `AUTH TLS` on the plain control connection, before the sign-in.
    Explicit,
    /// TLS from the first byte.
    Implicit,
}

/// What a block reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// SFTP over SSH.
    Sftp,
    /// FTP with TLS on the control and every data connection.
    Ftps(FtpsTls),
    /// Plain FTP, signed in as `anonymous`.
    Ftp,
    /// A local folder in place of a server.
    Directory,
}

/// What the block reaches, `None` for an empty block or a word [`validate`] refuses.
#[must_use]
pub fn protocol_of(block: &FileTransferBlock) -> Option<Protocol> {
    if block.directory.is_some() {
        return Some(Protocol::Directory);
    }
    match block.protocol.as_deref()? {
        "sftp" => Some(Protocol::Sftp),
        "ftp" => Some(Protocol::Ftp),
        "ftps" => match block.tls.as_deref() {
            None | Some("explicit") => Some(Protocol::Ftps(FtpsTls::Explicit)),
            Some("implicit") => Some(Protocol::Ftps(FtpsTls::Implicit)),
            Some(_) => None,
        },
        _ => None,
    }
}

/// The block's `port`, or the default its protocol takes.
#[must_use]
pub fn port_of(block: &FileTransferBlock) -> u16 {
    block.port.unwrap_or(match protocol_of(block) {
        Some(Protocol::Sftp) => crate::defaults::SFTP_PORT,
        Some(Protocol::Ftps(FtpsTls::Implicit)) => crate::defaults::FTPS_IMPLICIT_PORT,
        _ => crate::defaults::FTP_PORT,
    })
}

/// The `SHA256:` fingerprints `host_key` names, as written.
#[must_use]
pub fn host_keys_of(block: &FileTransferBlock) -> Vec<&str> {
    match block.host_key.as_ref() {
        Some(Setting::Text(one)) => vec![one.as_str()],
        Some(Setting::List(many)) => many.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

/// The 32 bytes an OpenSSH `SHA256:` fingerprint names, `None` for any other text. OpenSSH
/// prints the base64 without padding, and a padded copy reads the same.
#[must_use]
pub fn fingerprint(written: &str) -> Option<[u8; 32]> {
    let encoded = written.strip_prefix("SHA256:")?.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(encoded)
        .ok()?;
    bytes.try_into().ok()
}

/// The block's `timeout`, or 30 seconds where it names none.
///
/// # Errors
///
/// `E0601` for a value that is not a duration, for `false` and for zero, as
/// [`crate::ldap::timeout_for`] refuses them.
pub fn timeout_for(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<Duration, Diagnostic> {
    let key = format!("file_transfer.{name}.timeout");
    let help =
        "write how long one operation may wait on the server, as `30s`, or leave the key out";
    let Some(written) = block.timeout.as_ref() else {
        return Ok(crate::defaults::FILE_TRANSFER_TIMEOUT);
    };
    match crate::db::duration(&key, Some(written), origins, help)? {
        Some(zero) if zero.is_zero() => Err(crate::db::refuse(
            &key,
            &crate::value::as_written(written),
            "a timeout of zero stops every operation before it starts",
            help,
            origins,
        )),
        Some(timeout) => Ok(timeout),
        None => Ok(crate::defaults::FILE_TRANSFER_TIMEOUT),
    }
}

/// The block's pool bounds, read as a `[db.<name>]` block's are, over [`POOL_DEFAULTS`].
///
/// # Errors
///
/// Exactly [`crate::db::pool_of`]'s, naming `file_transfer.<name>.pool`.
pub fn pool_for(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<PoolBounds, Diagnostic> {
    crate::db::pool_over(
        &format!("file_transfer.{name}"),
        block.pool.as_ref(),
        POOL_DEFAULTS,
        origins,
    )
}

/// One host key a `known_hosts` line names for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownHostKey {
    /// The key type, one of [`HOST_KEY_TYPES`].
    pub algorithm: String,
    /// The public key in SSH wire form, as the server sends it in its key exchange reply.
    pub blob: Vec<u8>,
}

/// What a `known_hosts` file says about one host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownHosts {
    /// The keys the host may present. [`known_hosts_for`] returns at least one.
    pub keys: Vec<KnownHostKey>,
    /// The keys an `@revoked` line names. A server that presents one is refused even when it is
    /// also in `keys`.
    pub revoked: Vec<KnownHostKey>,
}

/// The bytes of the private key file at `path`, read from disk now.
///
/// The operator names this file in `[file_transfer.<name>] key_file`, and no program can change
/// the path, so the read asks no capability, as for [`known_hosts_in_file`]. `Core\FileTransfer`
/// calls it for each new SFTP connection, so a replaced key is used without a restart.
///
/// # Errors
///
/// The operating system's error when the file cannot be read.
pub fn key_file_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// The keys the `known_hosts` file at `path` names for `host` on `port`, read from disk now.
///
/// The operator names this file in `[file_transfer.<name>] known_hosts_file`, and no program can
/// change the path, so the read asks no capability. It lives here beside the other files the
/// configuration names, and `Core\FileTransfer` calls it for each new SFTP connection, so a key
/// removed from the file stops being accepted without a restart.
///
/// # Errors
///
/// The file cannot be read, with the operating system's reason, or [`known_hosts_for`]'s error.
pub fn known_hosts_in_file(
    path: &Path,
    host: &str,
    port: u16,
) -> Result<KnownHosts, KnownHostsError> {
    let text = std::fs::read_to_string(path)
        .map_err(|why| KnownHostsError::Unreadable(why.to_string()))?;
    known_hosts_for(&text, host, port).map_err(KnownHostsError::Invalid)
}

/// Why [`known_hosts_in_file`] gave no keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownHostsError {
    /// The file could not be read; the operating system's reason.
    Unreadable(String),
    /// The file was read, and [`known_hosts_for`] found no usable key or a broken line.
    Invalid(String),
}

/// The keys `text`, an OpenSSH `known_hosts` file, names for `host` on `port`.
///
/// A line matches when one of its comma-separated patterns does and no `!` pattern does, case
/// apart, with `*` and `?` as wildcards. On a port other than 22 the pattern is `[host]:port`, as
/// `ssh` writes it. A hashed pattern (`|1|salt|hash`) matches when the hash is HMAC-SHA-1 of that
/// text under the salt. An `@cert-authority` line is skipped, because the client verifies no host
/// certificate, and so is a key type outside [`HOST_KEY_TYPES`].
///
/// # Errors
///
/// A sentence for the operator: a matching line that cannot be read, or no usable key for the
/// host. It names the line number and never the line.
pub fn known_hosts_for(text: &str, host: &str, port: u16) -> Result<KnownHosts, String> {
    let host = host.to_ascii_lowercase();
    let target = if port == crate::defaults::SFTP_PORT {
        host
    } else {
        format!("[{host}]:{port}")
    };
    let mut found = KnownHosts::default();
    let mut skipped = 0_usize;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_ascii_whitespace();
        let Some(mut patterns) = fields.next() else {
            continue;
        };
        let marker = if patterns.starts_with('@') {
            let marker = patterns;
            let Some(next) = fields.next() else {
                continue;
            };
            patterns = next;
            Some(marker)
        } else {
            None
        };
        if !hosts_match(patterns, &target) {
            continue;
        }
        let (Some(algorithm), Some(encoded)) = (fields.next(), fields.next()) else {
            return Err(format!("line {number} names the host and no key"));
        };
        let revoked = match marker {
            None => false,
            Some("@revoked") => true,
            Some("@cert-authority") => {
                skipped += 1;
                continue;
            }
            Some(_) => {
                return Err(format!(
                    "line {number} starts with a marker that is not `@revoked` or \
                     `@cert-authority`"
                ));
            }
        };
        if !HOST_KEY_TYPES.contains(&algorithm) {
            skipped += 1;
            continue;
        }
        let blob = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| format!("line {number} has a key that is not base64"))?;
        if wire_name(&blob) != Some(algorithm.as_bytes()) {
            return Err(format!(
                "line {number} has a key whose content is not a `{algorithm}` key"
            ));
        }
        let key = KnownHostKey {
            algorithm: algorithm.to_owned(),
            blob,
        };
        if revoked {
            found.revoked.push(key);
        } else {
            found.keys.push(key);
        }
    }
    found.keys.retain(|key| !found.revoked.contains(key));
    if found.keys.is_empty() {
        return Err(if skipped == 0 {
            format!("it has no line for `{target}`")
        } else {
            format!(
                "it has no usable line for `{target}`. {skipped} line(s) name a host certificate \
                 authority or a key type the client does not verify"
            )
        });
    }
    Ok(found)
}

/// The key type at the start of an SSH wire-form public key: a 32-bit length and that many bytes.
fn wire_name(blob: &[u8]) -> Option<&[u8]> {
    let (length, rest) = blob.split_first_chunk::<4>()?;
    let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
    rest.get(..length)
}

/// Whether a `known_hosts` pattern list names `target`.
fn hosts_match(patterns: &str, target: &str) -> bool {
    if let Some(hashed) = patterns.strip_prefix("|1|") {
        return hashed_match(hashed, target);
    }
    let mut matched = false;
    for pattern in patterns.split(',') {
        if let Some(negated) = pattern.strip_prefix('!') {
            if glob(negated.to_ascii_lowercase().as_bytes(), target.as_bytes()) {
                return false;
            }
        } else if glob(pattern.to_ascii_lowercase().as_bytes(), target.as_bytes()) {
            matched = true;
        }
    }
    matched
}

/// `salt|hash` of a hashed line, both base64, against HMAC-SHA-1 of `target` under the salt.
fn hashed_match(hashed: &str, target: &str) -> bool {
    use hmac::{KeyInit as _, Mac as _};

    let engine = base64::engine::general_purpose::STANDARD;
    let Some((salt, hash)) = hashed.split_once('|') else {
        return false;
    };
    let (Ok(salt), Ok(hash)) = (engine.decode(salt), engine.decode(hash)) else {
        return false;
    };
    let mut mac = <hmac::Hmac<sha1::Sha1>>::new_from_slice(&salt)
        .expect("HMAC accepts a key of any length (RFC 2104 § 2)");
    mac.update(target.as_bytes());
    mac.verify_slice(&hash).is_ok()
}

/// `*` and `?` over bytes, as `ssh`'s `match_pattern` reads a host pattern.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skip| glob(rest, &text[skip..])),
        Some((b'?', rest)) => !text.is_empty() && glob(rest, &text[1..]),
        Some((byte, rest)) => text.first() == Some(byte) && glob(rest, &text[1..]),
    }
}

/// Makes every `[file_transfer.<name>]` `tls_ca_file`, `key_file` and `known_hosts_file` absolute
/// and trust-checked, and every `directory` absolute, against the file that wrote it. It reads the
/// key file's PEM label and the `known_hosts` lines for an `sftp` block's host.
///
/// # Errors
///
/// `E0607` for a file outside the trust boundary, `E0605` for one that cannot be read, and `E0601`
/// for a key file that is not a private key or a `known_hosts` file with no usable line for the
/// host.
pub fn canonicalize(
    config: &mut Config,
    table: &mut toml::value::Table,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
) -> Result<(), Diagnostic> {
    for (name, block) in &mut config.file_transfer {
        if let Some(written) = block
            .directory
            .as_deref()
            .filter(|written| !written.is_empty())
        {
            let base = crate::db::written_in(origins, &format!("file_transfer.{name}.directory"));
            let path = crate::resolve::absolute(base, Path::new(written))
                .to_string_lossy()
                .into_owned();
            crate::db::rewrite_in(table, "file_transfer", name, "directory", &path);
            block.directory = Some(path);
        }
        let port = port_of(block);
        let sftp_host = (protocol_of(block) == Some(Protocol::Sftp))
            .then(|| block.host.clone())
            .flatten();
        let trusted = |key: &str, written: &str, who: &str| {
            let base = crate::db::written_in(origins, &format!("file_transfer.{name}.{key}"));
            let path = crate::resolve::absolute(base, Path::new(written));
            files
                .trust(&path)
                .map_err(|why| crate::resolve::untrusted(&path, &why, who))
        };
        if let Some(written) = block.tls_ca_file.clone() {
            let path = trusted(
                "tls_ca_file",
                &written,
                "a `[file_transfer]` block's `tls_ca_file` names it, and whoever can write it \
                 chooses which server the password is sent to",
            )?
            .to_string_lossy()
            .into_owned();
            crate::db::rewrite_in(table, "file_transfer", name, "tls_ca_file", &path);
            block.tls_ca_file = Some(path);
        }
        if let Some(written) = block.key_file.clone() {
            let path = trusted(
                "key_file",
                &written,
                "a `[file_transfer]` block's `key_file` names it, and whoever can write it chooses \
                 the key the program signs in with",
            )?;
            let text = files.read(&path).map_err(|why| {
                crate::resolve::unreadable(
                    &path,
                    &why,
                    "a `[file_transfer]` block's `key_file` names it",
                )
            })?;
            match first_line(&text) {
                "-----BEGIN OPENSSH PRIVATE KEY-----" | "-----BEGIN PRIVATE KEY-----" => {}
                "-----BEGIN ENCRYPTED PRIVATE KEY-----" => {
                    return Err(refusal(
                        &format!("file_transfer.{name}.key_file"),
                        format!(
                            "`[file_transfer.{name}] key_file` is an encrypted PKCS#8 key, which \
                             is not supported"
                        ),
                        "An encrypted key must be an OpenSSH key file.",
                        "run `ssh-keygen -p -f <file>` to write it as an encrypted OpenSSH key",
                        origins,
                    ));
                }
                _ => {
                    return Err(refusal(
                        &format!("file_transfer.{name}.key_file"),
                        format!("`[file_transfer.{name}] key_file` is not a private key"),
                        "The file starts with no `-----BEGIN OPENSSH PRIVATE KEY-----` or \
                         `-----BEGIN PRIVATE KEY-----` line.",
                        "write the path of an OpenSSH or PKCS#8 private key file",
                        origins,
                    ));
                }
            }
            let path = path.to_string_lossy().into_owned();
            crate::db::rewrite_in(table, "file_transfer", name, "key_file", &path);
            block.key_file = Some(path);
        }
        if let Some(written) = block.known_hosts_file.clone() {
            let path = trusted(
                "known_hosts_file",
                &written,
                "a `[file_transfer]` block's `known_hosts_file` names it, and whoever can write it \
                 chooses which server the program trusts",
            )?;
            if let Some(host) = sftp_host.as_deref() {
                let text = files.read(&path).map_err(|why| {
                    crate::resolve::unreadable(
                        &path,
                        &why,
                        "a `[file_transfer]` block's `known_hosts_file` names it",
                    )
                })?;
                if let Err(why) = known_hosts_for(&text, host, port) {
                    return Err(refusal(
                        &format!("file_transfer.{name}.known_hosts_file"),
                        format!(
                            "`[file_transfer.{name}] known_hosts_file` has no key for the server: \
                             {why}"
                        ),
                        "The client accepts only a host key the file names.",
                        "add the server's key to the file, as `nvs` or `ssh-keyscan` prints it",
                        origins,
                    ));
                }
            }
            let path = path.to_string_lossy().into_owned();
            crate::db::rewrite_in(table, "file_transfer", name, "known_hosts_file", &path);
            block.known_hosts_file = Some(path);
        }
    }
    Ok(())
}

/// The first line of a key file, which names its PEM label. `nvs-ssh` reads an OpenSSH key, which
/// may be encrypted, and an unencrypted PKCS#8 key (`rule:core-classes/ssh-client`).
fn first_line(text: &str) -> &str {
    text.trim_start()
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end()
}

/// Every `[file_transfer.<name>]` block, asked of the merged tree.
///
/// # Errors
///
/// `E0601` for the first block whose `protocol` or `tls` is not a word it takes, that sends a
/// password in the clear, whose credential or host key is missing, whose `root` leaves itself,
/// or that sets a key it would never read.
pub fn validate(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    for (name, block) in &config.file_transfer {
        judge(name, block, origins)?;
    }
    Ok(())
}

/// Each key a block may set, by its name, and whether this block sets it.
///
/// A `_file` key comes before its inline sibling: the secret pass has already put the file's
/// content into the inline field, so when the file is set it is the key the operator wrote.
fn written(block: &FileTransferBlock) -> [(&'static str, bool); 21] {
    [
        ("protocol", block.protocol.is_some()),
        ("host", block.host.is_some()),
        ("port", block.port.is_some()),
        ("tls", block.tls.is_some()),
        ("tls_ca_file", block.tls_ca_file.is_some()),
        ("tls_pin", block.tls_pin.is_some()),
        ("tls_verify_host", block.tls_verify_host.is_some()),
        ("tls_verify", block.tls_verify.is_some()),
        ("tls_min_version", block.tls_min_version.is_some()),
        ("user", block.user.is_some()),
        ("password_file", block.password_file.is_some()),
        ("password", block.password.is_some()),
        ("key_file", block.key_file.is_some()),
        ("key_passphrase_file", block.key_passphrase_file.is_some()),
        ("key_passphrase", block.key_passphrase.is_some()),
        ("host_key", block.host_key.is_some()),
        ("known_hosts_file", block.known_hosts_file.is_some()),
        ("root", block.root.is_some()),
        ("timeout", block.timeout.is_some()),
        ("pool", block.pool.is_some()),
        ("directory", block.directory.is_some()),
    ]
}

/// The first of `keys` the block sets.
fn first_of(block: &FileTransferBlock, keys: &[&str]) -> Option<&'static str> {
    written(block)
        .into_iter()
        .find(|(key, set)| *set && keys.contains(key))
        .map(|(key, _)| key)
}

/// The SSH keys, which only an `sftp` block reads.
const SSH_KEYS: [&str; 5] = [
    "key_file",
    "key_passphrase",
    "key_passphrase_file",
    "host_key",
    "known_hosts_file",
];

fn judge(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let key = |key: &str| format!("file_transfer.{name}.{key}");
    if block.directory.is_some() {
        return directory(name, block, origins);
    }
    let Some(word) = block.protocol.as_deref() else {
        return match written(block).into_iter().find(|(_, set)| *set) {
            Some((written, _)) => Err(refusal(
                &key(written),
                format!("`[file_transfer.{name}]` sets `{written}` and no `protocol`"),
                "A block reaches a server over `sftp`, `ftps` or `ftp`, or reads a `directory`.",
                "write `protocol`, or `directory` for a folder on this machine",
                origins,
            )),
            None => Ok(()),
        };
    };
    if !matches!(word, "sftp" | "ftps" | "ftp") {
        return Err(refusal(
            &key("protocol"),
            format!("`[file_transfer.{name}] protocol = \"{word}\"` is not a protocol"),
            "`protocol` is `\"sftp\"`, `\"ftps\"` or `\"ftp\"`.",
            "write one of the three",
            origins,
        ));
    }
    if block.host.as_deref().is_none_or(str::is_empty) {
        return Err(refusal(
            &key("protocol"),
            format!("`[file_transfer.{name}]` has `protocol = \"{word}\"` and no `host`"),
            "The block names the server it connects to.",
            "write `host`",
            origins,
        ));
    }
    let password = first_of(block, &["password", "password_file"]);
    match word {
        "sftp" => sftp(name, block, origins)?,
        "ftps" => {
            if protocol_of(block).is_none() {
                return Err(refusal(
                    &key("tls"),
                    format!(
                        "`[file_transfer.{name}] tls = \"{}\"` is not a way to start TLS",
                        block.tls.as_deref().unwrap_or_default()
                    ),
                    "`tls` is `\"explicit\"` or `\"implicit\"`. A plain connection is \
                     `protocol = \"ftp\"`.",
                    "write one of the two, or leave the key out for `explicit`",
                    origins,
                ));
            }
            ftp_family(name, block, origins)?;
        }
        _ => {
            if let Some(written) = password {
                return Err(refusal(
                    &key(written),
                    format!("`[file_transfer.{name}]` has `protocol = \"ftp\"` and a `{written}`"),
                    "Plain FTP sends the password in clear text, so an `ftp` block signs in as \
                     `anonymous` and takes no password.",
                    "write `protocol = \"ftps\"` or `\"sftp\"`, as the server offers, or remove \
                     the password for an anonymous sign-in",
                    origins,
                ));
            }
            if let Some(written) = first_of(block, &["tls", "tls_ca_file"]) {
                return Err(refusal(
                    &key(written),
                    format!(
                        "`[file_transfer.{name}]` has `protocol = \"ftp\"` and sets `{written}`"
                    ),
                    "Plain FTP opens no TLS session, so the key would never be read.",
                    &format!("write `protocol = \"ftps\"`, or remove `{written}`"),
                    origins,
                ));
            }
            ftp_family(name, block, origins)?;
        }
    }
    if password.is_some() && block.user.is_none() {
        return Err(refusal(
            &key(password.unwrap_or_default()),
            format!("`[file_transfer.{name}]` has a password and no `user`"),
            "The server signs in with the user and the password together.",
            "write `user`, or remove the password",
            origins,
        ));
    }
    if let Some(root) = block.root.as_deref() {
        judge_root(name, root, origins)?;
    }
    timeout_for(name, block, origins)?;
    pool_for(name, block, origins)?;
    Ok(())
}

/// What an `sftp` block needs beyond any block: a user, a password or a key, and the host key it
/// trusts, and no TLS key.
fn sftp(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let key = |key: &str| format!("file_transfer.{name}.{key}");
    if let Some(written) = first_of(block, &["tls", "tls_ca_file"]) {
        return Err(refusal(
            &key(written),
            format!("`[file_transfer.{name}]` has `protocol = \"sftp\"` and sets `{written}`"),
            "SFTP is secured by SSH and the server's host key, not by TLS, so the key would never \
             be read.",
            &format!("remove `{written}`"),
            origins,
        ));
    }
    if block.user.is_none() {
        return Err(refusal(
            &key("protocol"),
            format!("`[file_transfer.{name}]` has `protocol = \"sftp\"` and no `user`"),
            "An SSH server signs in a named user.",
            "write `user`",
            origins,
        ));
    }
    if first_of(block, &["password", "password_file", "key_file"]).is_none() {
        return Err(refusal(
            &key("user"),
            format!("`[file_transfer.{name}]` has `protocol = \"sftp\"` and no credential"),
            "The SSH sign-in needs a password or a private key.",
            "write `password_file`, `password` or `key_file`",
            origins,
        ));
    }
    if block.key_file.is_none()
        && let Some(written) = first_of(block, &["key_passphrase", "key_passphrase_file"])
    {
        return Err(refusal(
            &key(written),
            format!("`[file_transfer.{name}]` sets `{written}` and no `key_file`"),
            "The passphrase decrypts `key_file`, so without one it would never be read.",
            "write `key_file`, or remove the passphrase",
            origins,
        ));
    }
    match (block.host_key.as_ref(), block.known_hosts_file.as_ref()) {
        (None, None) => Err(refusal(
            &key("host_key"),
            format!("`[file_transfer.{name}]` has `protocol = \"sftp\"` and no host key"),
            "The client trusts only a host key the operator wrote. A first connection that \
             trusted any key could be answered by an attacker between the two machines.",
            "write `host_key`, the server's `SHA256:` fingerprint, or `known_hosts_file`",
            origins,
        )),
        (Some(_), Some(_)) => Err(refusal(
            &key("known_hosts_file"),
            format!("`[file_transfer.{name}]` sets both `host_key` and `known_hosts_file`"),
            "The block trusts one of the two, so the other would never be read.",
            "keep one of the two",
            origins,
        )),
        (Some(_), None) => {
            // `host_keys_of` gives nothing for a `true` or a number, so that is refused too.
            let fingerprints = host_keys_of(block);
            if fingerprints.is_empty() || fingerprints.iter().any(|one| fingerprint(one).is_none())
            {
                return Err(refusal(
                    &key("host_key"),
                    format!(
                        "`[file_transfer.{name}] host_key` is not a list of `SHA256:` fingerprints"
                    ),
                    "A fingerprint is `SHA256:` and the base64 of 32 bytes, as `ssh-keygen -lf` \
                     prints it.",
                    "write the server's fingerprint, or a list of them",
                    origins,
                ));
            }
            Ok(())
        }
        (None, Some(_)) => Ok(()),
    }
}

/// What an `ftp` or `ftps` block must not set: an SSH key.
fn ftp_family(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    match first_of(block, &SSH_KEYS) {
        Some(written) => Err(refusal(
            &format!("file_transfer.{name}.{written}"),
            format!(
                "`[file_transfer.{name}]` has `protocol = \"{}\"` and sets `{written}`",
                block.protocol.as_deref().unwrap_or_default()
            ),
            "Only an `sftp` block signs in with SSH, so the key would never be read.",
            &format!("write `protocol = \"sftp\"`, or remove `{written}`"),
            origins,
        )),
        None => Ok(()),
    }
}

/// A `directory` block reads a folder on this machine, so every key only a connection reads would
/// be read and never used.
fn directory(
    name: &str,
    block: &FileTransferBlock,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let written = written(block)
        .into_iter()
        .find(|(key, set)| *set && *key != "directory")
        .map(|(key, _)| key);
    match written {
        Some(key) => Err(refusal(
            &format!("file_transfer.{name}.{key}"),
            format!("`[file_transfer.{name}]` has a `directory` and sets `{key}`"),
            "A directory block reads files on this machine and opens no connection, so the key \
             would never be read.",
            &format!("remove `{key}`, or remove `directory` to reach a server"),
            origins,
        )),
        None if block.directory.as_deref() == Some("") => Err(refusal(
            &format!("file_transfer.{name}.directory"),
            format!("`[file_transfer.{name}] directory` is empty"),
            "The block reads the folder it names.",
            "write the path of a folder",
            origins,
        )),
        None => Ok(()),
    }
}

/// `root` is a folder on the server: no part of it is `..`, and it has no NUL, CR or LF, which on
/// FTP would end the command it is sent in.
fn judge_root(
    name: &str,
    root: &str,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let control = root.bytes().any(|byte| matches!(byte, 0 | b'\r' | b'\n'));
    let parent = root.split('/').any(|part| part == "..");
    if root.is_empty() || control || parent {
        return Err(refusal(
            &format!("file_transfer.{name}.root"),
            format!("`[file_transfer.{name}] root` is not a folder on the server"),
            "`root` is a path with no `..` part and no NUL, CR or LF. Every path a program \
             passes is joined to it.",
            "write the server folder, as `/upload`, or leave the key out for the folder the \
             sign-in starts in",
            origins,
        ));
    }
    Ok(())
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

    /// An Ed25519 public key in wire form, base64: the type name and 32 bytes of key.
    fn ed25519_line_key() -> String {
        let mut blob = Vec::new();
        blob.extend_from_slice(&11_u32.to_be_bytes());
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32_u32.to_be_bytes());
        blob.extend_from_slice(&[7; 32]);
        base64::engine::general_purpose::STANDARD.encode(blob)
    }

    /// A plain line matches its host on port 22 and `[host]:port` elsewhere, a negated pattern
    /// wins, a wildcard matches, and a host with no line is an error naming it.
    #[test]
    fn a_known_hosts_line_matches_its_host_and_port() {
        let key = ed25519_line_key();
        let text = format!(
            "# comment\nsftp.example.com,10.0.0.5 ssh-ed25519 {key} ops\n\
             [sftp.example.com]:2222 ssh-ed25519 {key}\n*.partner.test,!bad.partner.test ssh-ed25519 {key}\n"
        );
        assert_eq!(
            known_hosts_for(&text, "SFTP.example.com", 22)
                .unwrap()
                .keys
                .len(),
            1
        );
        assert_eq!(
            known_hosts_for(&text, "sftp.example.com", 2222)
                .unwrap()
                .keys
                .len(),
            1
        );
        assert!(known_hosts_for(&text, "a.partner.test", 22).is_ok());
        let refused = known_hosts_for(&text, "bad.partner.test", 22).unwrap_err();
        assert!(refused.contains("bad.partner.test"), "{refused}");
        assert!(known_hosts_for(&text, "sftp.example.com", 2200).is_err());
    }

    /// A hashed line matches the host it was hashed from, which is `ssh-keygen -H`'s output for
    /// `sftp.example.com` under a fixed salt.
    #[test]
    fn a_hashed_known_hosts_line_matches_its_host() {
        use hmac::{KeyInit as _, Mac as _};
        let engine = base64::engine::general_purpose::STANDARD;
        let salt = [3_u8; 20];
        let mut mac = <hmac::Hmac<sha1::Sha1>>::new_from_slice(&salt).unwrap();
        mac.update(b"sftp.example.com");
        let hash = mac.finalize().into_bytes();
        let text = format!(
            "|1|{}|{} ssh-ed25519 {}\n",
            engine.encode(salt),
            engine.encode(hash),
            ed25519_line_key()
        );
        assert!(known_hosts_for(&text, "sftp.example.com", 22).is_ok());
        assert!(known_hosts_for(&text, "other.example.com", 22).is_err());
    }

    /// A revoked key is not trusted, a certificate authority and an `ssh-dss` key are skipped and
    /// counted, and a key whose content names another type is an error.
    #[test]
    fn a_revoked_or_unusable_known_hosts_line_gives_no_key() {
        let key = ed25519_line_key();
        let revoked = format!("h ssh-ed25519 {key}\n@revoked h ssh-ed25519 {key}\n");
        assert!(known_hosts_for(&revoked, "h", 22).is_err());
        let skipped = format!("@cert-authority h ssh-ed25519 {key}\nh ssh-dss AAAA\n");
        let refused = known_hosts_for(&skipped, "h", 22).unwrap_err();
        assert!(refused.contains("2 line(s)"), "{refused}");
        let mislabelled = format!("h ecdsa-sha2-nistp256 {key}\n");
        assert!(known_hosts_for(&mislabelled, "h", 22).is_err());
    }

    /// A fingerprint is `SHA256:` and 32 bytes of base64, padded or not.
    #[test]
    fn a_host_key_fingerprint_is_sha256_of_32_bytes() {
        let encoded = base64::engine::general_purpose::STANDARD_NO_PAD.encode([9_u8; 32]);
        assert_eq!(fingerprint(&format!("SHA256:{encoded}")), Some([9; 32]));
        assert_eq!(fingerprint(&format!("SHA256:{encoded}=")), Some([9; 32]));
        assert_eq!(fingerprint(&format!("MD5:{encoded}")), None);
        assert_eq!(fingerprint("SHA256:AAAA"), None);
    }

    /// The port follows the protocol and the way TLS starts.
    #[test]
    fn the_port_follows_the_protocol() {
        let block = |protocol: &str, tls: Option<&str>| FileTransferBlock {
            protocol: Some(protocol.to_owned()),
            tls: tls.map(str::to_owned),
            ..FileTransferBlock::default()
        };
        assert_eq!(port_of(&block("sftp", None)), 22);
        assert_eq!(port_of(&block("ftp", None)), 21);
        assert_eq!(port_of(&block("ftps", None)), 21);
        assert_eq!(port_of(&block("ftps", Some("implicit"))), 990);
    }

    /// A path with a `..` part, or a CR, LF or NUL, is not a root.
    #[test]
    fn a_root_that_leaves_itself_does_not_boot() {
        let origins = BTreeMap::new();
        assert!(judge_root("p", "/upload/in", &origins).is_ok());
        for root in ["", "/upload/../etc", "..", "/a\r\nDELE b", "/a\0"] {
            assert!(judge_root("p", root, &origins).is_err(), "{root:?}");
        }
    }
}
