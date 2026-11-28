//! The `[file_transfer.<name>]` block and `[capabilities.file_transfer] connect`
//! (`rule:core-classes/file-transfer`), as the boot reads them: each protocol boots, each refused
//! shape fails naming its key, and a secret file's content never appears in a refusal.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use nvs_config::capability::{Cap, Scope};
use nvs_config::file_transfer::{FtpsTls, Protocol, port_of, protocol_of};
use nvs_config::resolve::{Files, Resolved, Roots, resolve};
use nvs_config::trust::Untrusted;
use nvs_diagnostics::{Diagnostic, SourceMap, code};

/// A path written with `/` separators, as the host spells it.
fn p(path: &str) -> PathBuf {
    path.split('/').collect()
}

/// The files a case describes. Every one of them passes the trust check.
#[derive(Default)]
struct Fake {
    files: BTreeMap<PathBuf, String>,
}

impl Fake {
    fn with(entries: &[(&str, &str)]) -> Self {
        Self {
            files: entries
                .iter()
                .map(|(path, text)| (p(path), (*text).to_owned()))
                .collect(),
        }
    }
}

impl Files for Fake {
    fn trust(&self, path: &Path) -> Result<PathBuf, Untrusted> {
        if self.exists(path) {
            Ok(path.to_path_buf())
        } else {
            Err(Untrusted::Unreadable("no such file".to_owned()))
        }
    }

    fn canonical(&self, path: &Path) -> Result<PathBuf, String> {
        Ok(path.to_path_buf())
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_owned())
    }

    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, String> {
        self.read(path).map(String::into_bytes)
    }

    fn exposure(&self, _: &Path) -> Option<String> {
        None
    }

    fn list(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        Ok(self
            .files
            .keys()
            .filter(|path| path.parent() == Some(dir))
            .cloned()
            .collect())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.contains_key(path) || self.files.keys().any(|file| file.starts_with(path))
    }
}

/// The content of the password file, which no refusal may show.
const SECRET: &str = "Kx7-file-transfer-canary";

/// A fingerprint of 32 bytes, as `ssh-keygen -lf` prints one.
fn host_key() -> String {
    let encoded = base64::engine::general_purpose::STANDARD_NO_PAD.encode([9_u8; 32]);
    format!("SHA256:{encoded}")
}

/// A `known_hosts` line for `host`, with an Ed25519 key of 32 bytes.
fn known_hosts_line(host: &str) -> String {
    let mut blob = Vec::new();
    blob.extend_from_slice(&11_u32.to_be_bytes());
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&32_u32.to_be_bytes());
    blob.extend_from_slice(&[5; 32]);
    let key = base64::engine::general_purpose::STANDARD.encode(blob);
    format!("{host} ssh-ed25519 {key}\n")
}

/// The files every case has beside its `nvs.toml`: a password, a private key and a
/// `known_hosts` file that names `sftp.example.com` alone.
fn fake(block: &str) -> Fake {
    let hosts = known_hosts_line("sftp.example.com");
    Fake::with(&[
        ("etc/nvs.toml", block),
        ("etc/secrets/password", &format!("{SECRET}\n")),
        ("etc/secrets/passphrase", &format!("{SECRET}\n")),
        (
            "etc/secrets/key",
            "-----BEGIN OPENSSH PRIVATE KEY-----\n-----END OPENSSH PRIVATE KEY-----\n",
        ),
        ("etc/secrets/not-a-key", "ssh-ed25519 AAAA\n"),
        (
            "etc/secrets/encrypted-pkcs8",
            "-----BEGIN ENCRYPTED PRIVATE KEY-----\n-----END ENCRYPTED PRIVATE KEY-----\n",
        ),
        ("etc/known_hosts", &hosts),
    ])
}

fn resolved(block: &str) -> Resolved {
    let mut sources = SourceMap::new();
    resolve(
        &Roots::Files(vec![p("etc/nvs.toml")]),
        &mut sources,
        &fake(block),
    )
    .unwrap_or_else(|err| panic!("{block}\n-- refused: {} [{:?}]", err.message, err.notes))
}

fn refusal(block: &str) -> Diagnostic {
    let mut sources = SourceMap::new();
    resolve(
        &Roots::Files(vec![p("etc/nvs.toml")]),
        &mut sources,
        &fake(block),
    )
    .err()
    .unwrap_or_else(|| panic!("{block}\n-- was accepted, and should not have been"))
}

fn sftp() -> String {
    format!(
        "[file_transfer.partner]\nprotocol = \"sftp\"\nhost = \"sftp.example.com\"\n\
         user = \"upload\"\npassword_file = \"secrets/password\"\nhost_key = \"{}\"\n",
        host_key()
    )
}

const FTPS: &str = "[file_transfer.partner]\nprotocol = \"ftps\"\nhost = \"ftp.example.com\"\n\
                    user = \"upload\"\npassword_file = \"secrets/password\"\n";

const FTP: &str = "[file_transfer.mirror]\nprotocol = \"ftp\"\nhost = \"ftp.example.org\"\n";

/// Each protocol boots, and its port and TLS start follow the block.
#[test]
fn each_protocol_boots() {
    let tree = resolved(&sftp());
    let block = &tree.config.file_transfer["partner"];
    assert_eq!(protocol_of(block), Some(Protocol::Sftp));
    assert_eq!(port_of(block), 22);

    let tree = resolved(FTPS);
    let block = &tree.config.file_transfer["partner"];
    assert_eq!(protocol_of(block), Some(Protocol::Ftps(FtpsTls::Explicit)));
    assert_eq!(port_of(block), 21);

    let tree = resolved(&format!("{FTPS}tls = \"implicit\"\n"));
    let block = &tree.config.file_transfer["partner"];
    assert_eq!(protocol_of(block), Some(Protocol::Ftps(FtpsTls::Implicit)));
    assert_eq!(port_of(block), 990);

    let tree = resolved(FTP);
    let block = &tree.config.file_transfer["mirror"];
    assert_eq!(protocol_of(block), Some(Protocol::Ftp));
    assert_eq!(port_of(block), 21);

    // Anonymous FTPS: no user and no password.
    resolved("[file_transfer.p]\nprotocol = \"ftps\"\nhost = \"ftp.example.com\"\n");
    // An empty block, as the shipped default file shows one.
    resolved("[file_transfer.partner]\n");
}

/// An SFTP block trusts a `known_hosts` file read at boot, and signs in with an encrypted key.
#[test]
fn an_sftp_block_reads_its_known_hosts_and_key_files() {
    let tree = resolved(
        "[file_transfer.partner]\nprotocol = \"sftp\"\nhost = \"sftp.example.com\"\n\
         user = \"upload\"\nkey_file = \"secrets/key\"\n\
         key_passphrase_file = \"secrets/passphrase\"\nknown_hosts_file = \"known_hosts\"\n",
    );
    let block = &tree.config.file_transfer["partner"];
    assert_eq!(
        block.known_hosts_file.as_deref().map(PathBuf::from),
        Some(p("etc/known_hosts"))
    );
    assert_eq!(
        block.key_file.as_deref().map(PathBuf::from),
        Some(p("etc/secrets/key"))
    );
}

/// A directory block boots alone, and its path is made absolute against the file that wrote it.
#[test]
fn a_directory_block_boots_and_its_path_is_absolute() {
    let tree = resolved("[file_transfer.local]\ndirectory = \"transfer\"\n");
    let block = &tree.config.file_transfer["local"];
    assert_eq!(protocol_of(block), Some(Protocol::Directory));
    assert_eq!(
        block.directory.as_deref().map(PathBuf::from),
        Some(p("etc/transfer"))
    );
}

/// The grant names blocks, and a block it does not name is not opened.
#[test]
fn the_connect_grant_names_blocks() {
    let text = format!(
        "{}\n[capabilities.file_transfer]\nconnect = [\"partner\"]\n",
        sftp()
    );
    let tree = resolved(&text);
    let caps = tree
        .config
        .capabilities
        .as_ref()
        .expect("the tree has a grant");
    let fs = fake(&text);
    assert_eq!(Cap::FileTransferConnect.name(), "file_transfer.connect");
    assert!(caps.allows(Cap::FileTransferConnect, Scope::Name("partner"), &fs));
    assert!(!caps.allows(Cap::FileTransferConnect, Scope::Name("other"), &fs));
}

/// Every refused shape fails at boot naming its key, and none of the refusals shows the password
/// file's content.
#[test]
fn each_refused_shape_fails_naming_its_key() {
    let sftp = sftp();
    let without = |text: &str, line: &str| text.replace(line, "");
    let password = "password_file = \"secrets/password\"\n";
    let host_key_line = format!("host_key = \"{}\"\n", host_key());
    let cases: Vec<(String, &str)> = vec![
        (
            format!("{FTP}user = \"anonymous\"\n{password}"),
            "password_file",
        ),
        (format!("{FTP}password = \"s3cret\"\n"), "password"),
        (format!("{FTP}tls = \"explicit\"\n"), "tls"),
        (format!("{FTPS}tls = \"none\"\n"), "tls"),
        (format!("{FTPS}host_key = \"{}\"\n", host_key()), "host_key"),
        (format!("{FTPS}key_file = \"secrets/key\"\n"), "key_file"),
        (
            format!("{FTP}known_hosts_file = \"known_hosts\"\n"),
            "known_hosts_file",
        ),
        (without(&sftp, &host_key_line), "host_key"),
        (
            format!("{sftp}known_hosts_file = \"known_hosts\"\n"),
            "known_hosts_file",
        ),
        (format!("{sftp}tls = \"implicit\"\n"), "tls"),
        (
            format!("{sftp}tls_ca_file = \"known_hosts\"\n"),
            "tls_ca_file",
        ),
        (format!("{sftp}tls_verify = false\n"), "tls_verify"),
        (
            format!("{sftp}key_passphrase_file = \"secrets/passphrase\"\n"),
            "key_passphrase_file",
        ),
        (without(&sftp, "user = \"upload\"\n"), "user"),
        (without(&sftp, password), "password"),
        (sftp.replace(&host_key(), "SHA256:AAAA"), "host_key"),
        (sftp.replace(&host_key(), "MD5:aa:bb"), "host_key"),
        (format!("{sftp}root = \"/upload/../etc\"\n"), "root"),
        (format!("{sftp}root = \"/a\\r\\nDELE b\"\n"), "root"),
        (format!("{sftp}timeout = \"0s\"\n"), "timeout"),
        (sftp.replace("\"sftp\"", "\"scp\""), "protocol"),
        (sftp.replace("host = \"sftp.example.com\"\n", ""), "host"),
        (
            "[file_transfer.p]\nhost = \"sftp.example.com\"\n".to_owned(),
            "protocol",
        ),
        (
            "[file_transfer.p]\nprotocol = \"ftps\"\nhost = \"ftp.example.com\"\n\
             password_file = \"secrets/password\"\n"
                .to_owned(),
            "user",
        ),
        (
            "[file_transfer.local]\ndirectory = \"transfer\"\nhost = \"sftp.example.com\"\n"
                .to_owned(),
            "host",
        ),
        (
            "[file_transfer.local]\ndirectory = \"transfer\"\nprotocol = \"sftp\"\n".to_owned(),
            "protocol",
        ),
        (
            sftp.replace(&host_key_line, "known_hosts_file = \"known_hosts\"\n")
                .replace("sftp.example.com", "other.example.com"),
            "known_hosts_file",
        ),
        (
            sftp.replace(&host_key_line, "known_hosts_file = \"missing\"\n"),
            "missing",
        ),
        (
            format!("{sftp}key_file = \"secrets/not-a-key\"\n"),
            "key_file",
        ),
        (
            format!("{sftp}key_file = \"secrets/encrypted-pkcs8\"\n"),
            "key_file",
        ),
    ];
    for (text, key) in &cases {
        let refused = refusal(text);
        let shown = format!("{refused:?}");
        assert!(
            shown.contains(&format!("`{key}`"))
                || shown.contains(&format!(".{key}"))
                || shown.contains(&format!("{key}`")),
            "the refusal of\n{text}\n-- does not name `{key}`: {shown}",
        );
        assert!(
            !shown.contains(SECRET),
            "the refusal of\n{text}\n-- shows the secret file's content: {shown}",
        );
    }
    let ftp_password = refusal(&format!("{FTP}user = \"anonymous\"\n{password}"));
    assert_eq!(ftp_password.code, Some(code::E_BAD_DIRECTIVE));
}
