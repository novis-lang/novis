//! What `nvs debug` serves the viewer with: a token on every bind, and a TLS configuration off
//! loopback (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! The token is needed on loopback too, because every local account and every page that reaches a
//! loopback port can otherwise read the spool's request data through the viewer's API.
//!
//! `[debug] tls_cert_file`, `tls_key_file` and `token_file` name files somebody brought. Without
//! them, or when a named file does not exist, the service uses its own, generated once into the
//! data folder's private `debug/` directory ([`nvs_config::data::Folder::viewer_secrets`]) and kept,
//! so a restart serves the same link and a browser keeps the exception it made for the
//! certificate. The certificate is self-signed with `rcgen` for `localhost` and the bound address,
//! and the token is [`nvs_config::viewer::token`]'s.
//!
//! **Every problem names its file and its fix**
//! (`rule:security/a-failed-tls-connection-names-its-fix`). A named file that does not exist is a warning that names `[debug] tls_cert_file`, because
//! browsers warn about the generated certificate. A file that cannot be loaded stops the service
//! with what is wrong: no PEM certificate, no PEM key, a key encrypted with a password, or a key
//! that belongs to another certificate. At start, [`warnings`] reads the first certificate and
//! warns when it has expired, expires within 14 days or is not for the bound address.
//!
//! **The two halves a team commits** (`rule:testing/a-server-is-reached-by-listed-keys-only`).
//! `nvs debug key` ([`KeyArgs`]) makes the developer's Ed25519 key pair once, in the developer's own
//! folder ([`nvs_config::data::developer`]), in a file only their account reads, and prints its
//! public half for `[debug.remote] keys`. `nvs debug fingerprint` ([`FingerprintArgs`]) prints the
//! `[[debug.server]] fingerprint` line: the SHA-256 of the public key of the certificate the remote
//! service presents ([`remote_files`]). That is `[debug] tls_cert_file` where it and its key exist,
//! and otherwise `debug/remote.crt`, generated once with an empty subject and no names, because
//! the developer's viewer checks it by its fingerprint and a scan should find no text in it.
//!
//! **Who reaches the remote listener.** [`remote_config`] is TLS 1.3 alone, with a [`Verifier`]
//! that passes a client certificate whose Ed25519 key [`Gate`] lists and reads nothing else in it.
//! Every refusal is one error, so it ends with one alert. The key a refused handshake presented
//! is kept on its thread for the listener's log record ([`presented`]), and each connection, end
//! and refusal is a `remote` log record ([`remote_log`]).
//!
//! **What it spends:** one token file the first time the service runs, one certificate generation
//! the first time it runs off loopback, one parse of the certificate at start, and the
//! configuration and token for the service's life. Each viewer request costs one comparison of
//! the token, in constant time.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nvs_config::viewer::write_private;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use x509_parser::prelude::{FromDer, GeneralName, X509Certificate};

use super::listen::Listen;

/// How long a loopback cookie lasts, in seconds: 400 days, the longest a browser keeps one.
pub(crate) const LOOPBACK_MAX_AGE: u32 = 34_560_000;

/// The token one service serves with, the cookie that carries it, and off loopback the TLS
/// configuration.
pub(crate) struct Secure {
    tls: Option<Arc<rustls::ServerConfig>>,
    token: String,
    token_file: PathBuf,
    cookie: String,
}

impl Secure {
    /// The overrides `listen` names where their files exist, and the generated files otherwise.
    /// The TLS files are read only when `addr` is off loopback. The error is the message to print.
    pub(crate) fn load(
        listen: &Listen,
        folder: &nvs_config::data::Folder,
        addr: SocketAddr,
    ) -> Result<Self, String> {
        let [own_cert, own_key, own_token] = folder.viewer_secrets();
        let tls = if addr.ip().is_loopback() {
            None
        } else {
            let (cert, key, named) = match (
                given(listen.cert.as_deref(), "tls_cert_file"),
                given(listen.key.as_deref(), "tls_key_file"),
            ) {
                (Some(cert), Some(key)) => (cert, key, true),
                _ => {
                    if !own_cert.exists() || !own_key.exists() {
                        generate(&own_cert, &own_key, addr.ip())?;
                    }
                    (own_cert, own_key, false)
                }
            };
            let (config, leaf) = config(&cert, &key)?;
            for warning in warnings(&leaf, SystemTime::now(), addr.ip(), &cert, named) {
                eprintln!("warning: {warning}");
            }
            Some(Arc::new(config))
        };
        let (token, token_file) = token_and_file(listen, &own_token)?;
        // `__Host-` makes the browser keep the cookie only when it is `Secure`, so it needs TLS.
        // A browser sends a loopback cookie to every port of the address, so its name is the
        // token's hash: every local service of one person shares it, and a service with another
        // token, such as a server's behind a tunnel, sets one of its own name.
        let cookie = match tls {
            Some(_) => "__Host-nvs-debug".to_owned(),
            None => nvs_config::viewer::loopback_cookie(&token),
        };
        Ok(Self {
            tls,
            token,
            token_file,
            cookie,
        })
    }

    /// The file the token was read from, which the service's entry names.
    pub(crate) fn token_file(&self) -> &Path {
        &self.token_file
    }

    /// The TLS configuration, off loopback.
    pub(crate) fn tls(&self) -> Option<Arc<rustls::ServerConfig>> {
        self.tls.clone()
    }

    /// The name of the cookie that carries the token.
    pub(crate) fn cookie(&self) -> &str {
        &self.cookie
    }

    /// The `Set-Cookie` value that stores `token` in the browser. `Secure` goes with TLS alone.
    /// On loopback the cookie lasts [`LOOPBACK_MAX_AGE`] and is renewed on each admitted page
    /// request, so one browser stays signed in. Off loopback it is a session cookie, because a
    /// host other people reach is not one browser's.
    pub(crate) fn set_cookie(&self, token: &str) -> String {
        match self.tls {
            Some(_) => format!(
                "{}={token}; Path=/; Secure; HttpOnly; SameSite=Strict",
                self.cookie
            ),
            None => format!(
                "{}={token}; Path=/; Max-Age={LOOPBACK_MAX_AGE}; HttpOnly; SameSite=Strict",
                self.cookie
            ),
        }
    }

    /// Whether the cookie lasts and is renewed: on loopback alone.
    pub(crate) fn renews(&self) -> bool {
        self.tls.is_none()
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    /// Whether `presented` is the token, compared in time that does not depend on where they differ.
    pub(crate) fn admits(&self, presented: &str) -> bool {
        let (a, b) = (self.token.as_bytes(), presented.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

/// The token `[debug] token_file` names, or the person's own one, created the first time
/// ([`nvs_config::viewer::token`], which falls back to `own`, the data folder's file, only where
/// no developer folder exists). A named file that does not exist is a warning here.
/// `nvs debug link`, `nvs debug open` and the language server read it the same way, so every link
/// is the one the service admits.
pub(crate) fn token(listen: &Listen, own: &Path) -> Result<String, String> {
    token_and_file(listen, own).map(|(token, _)| token)
}

/// [`token`], and the file it was read from.
pub(crate) fn token_and_file(listen: &Listen, own: &Path) -> Result<(String, PathBuf), String> {
    let named = given(listen.token.as_deref(), "token_file");
    nvs_config::viewer::token(named.as_deref(), own)
}

/// `path` when it is set and its file exists. A set path whose file does not exist is
/// [`missing`]'s warning, and the generated file is used. `key` is the `[debug]` key that set it.
fn given(path: Option<&Path>, key: &str) -> Option<PathBuf> {
    let path = path?;
    if path.exists() {
        return Some(path.to_owned());
    }
    eprintln!("{}", missing(path, key));
    None
}

/// The warning for `[debug] <key>` naming `path`, a file that does not exist.
fn missing(path: &Path, key: &str) -> String {
    let uses = if key == "token_file" {
        "`nvs debug` uses the token file it created."
    } else {
        "`nvs debug` uses the certificate it created, and browsers show a warning for that \
         certificate. To fix it, set `[debug] tls_cert_file` and `tls_key_file` to files that exist."
    };
    format!(
        "warning: `[debug] {key}` is `{}`, and that file does not exist. {uses}",
        path.display()
    )
}

/// A self-signed certificate for `localhost` and `ip`, and its key, written to `cert` and `key`.
/// Its subject is empty, so it carries only the names: `rcgen`'s default subject is a text a scan
/// can search for.
fn generate(cert: &Path, key: &Path, ip: IpAddr) -> Result<(), String> {
    let mut names = vec!["localhost".to_owned()];
    if !ip.is_unspecified() {
        names.push(ip.to_string());
    }
    let failed = |err: rcgen::Error| format!("cannot create the debug viewer's certificate: {err}");
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(failed)?;
    let mut params = rcgen::CertificateParams::new(names).map_err(failed)?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    let made = params.self_signed(&pair).map_err(failed)?;
    write_private(key, pair.serialize_pem().as_bytes())?;
    write_private(cert, made.pem().as_bytes())
}

/// The server configuration for the certificate chain in `cert` and the key in `key`, and the
/// chain's first certificate. Each error names the file and its fix.
fn config(
    cert: &Path,
    key: &Path,
) -> Result<(rustls::ServerConfig, CertificateDer<'static>), String> {
    let chain = chain(&read(cert, "tls_cert_file")?, cert)?;
    let private = private_key(&read(key, "tls_key_file")?, key)?;
    let leaf = chain[0].clone();
    Ok((build(chain, private, cert, key)?, leaf))
}

/// The bytes of `path`, which `[debug] <key>` or the generated file names.
fn read(path: &Path, key: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|err| {
        format!(
            "`nvs debug` cannot read `{}`: {err}. Set `[debug] {key}` to a file this account can \
             read.",
            path.display()
        )
    })
}

/// The certificates in the PEM text `pem` from `path`, which has at least one.
fn chain(pem: &[u8], path: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let chain = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_default();
    if chain.is_empty() {
        return Err(format!(
            "`{}` contains no certificate in PEM format. A PEM certificate starts with the line \
             `-----BEGIN CERTIFICATE-----`. Set `[debug] tls_cert_file` to such a file.",
            path.display()
        ));
    }
    Ok(chain)
}

/// The private key in the PEM text `pem` from `path`. A key encrypted with a password cannot be
/// read, and its error gives the command that decrypts it.
fn private_key(pem: &[u8], path: &Path) -> Result<PrivateKeyDer<'static>, String> {
    let text = String::from_utf8_lossy(pem);
    if text.contains("ENCRYPTED PRIVATE KEY") || text.contains("Proc-Type: 4,ENCRYPTED") {
        return Err(format!(
            "the key `{p}` is encrypted with a password, and `nvs debug` can only read a key \
             without one. Decrypt it with `openssl pkey -in {p} -out plain.pem`, and set \
             `[debug] tls_key_file` to `plain.pem`.",
            p = path.display()
        ));
    }
    PrivateKeyDer::from_pem_slice(pem).map_err(|_| {
        format!(
            "`{}` contains no private key in PEM format. A PEM key starts with a line such as \
             `-----BEGIN PRIVATE KEY-----`. Set `[debug] tls_key_file` to such a file.",
            path.display()
        )
    })
}

/// The server configuration for `chain` and `private`, read from `cert` and `key`.
fn build(
    chain: Vec<CertificateDer<'static>>,
    private: PrivateKeyDer<'static>,
    cert: &Path,
    key: &Path,
) -> Result<rustls::ServerConfig, String> {
    let mut config = rustls::ServerConfig::builder_with_provider(nvs_host::tls::provider())
        .with_safe_default_protocol_versions()
        .map_err(|err| err.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, private)
        .map_err(|err| unusable(&err, cert, key))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// The message for a certificate `cert` and key `key` that `rustls` would not use.
fn unusable(err: &rustls::Error, cert: &Path, key: &Path) -> String {
    match err {
        rustls::Error::InconsistentKeys(_) => format!(
            "the key `{}` does not belong to the certificate `{}`. Set `[debug] tls_cert_file` \
             and `tls_key_file` to a certificate and its own key.",
            key.display(),
            cert.display()
        ),
        err => format!(
            "`nvs debug` cannot use the certificate `{}` with the key `{}`: {err}.",
            cert.display(),
            key.display()
        ),
    }
}

/// How soon before its expiry a certificate gets a warning at start.
const EXPIRES_SOON: i64 = 14 * 86_400;

/// The start-up warnings for the certificate `der` that `path` holds, checked at `now` for a
/// viewer bound to `ip`: expired, expires within 14 days, or not for `ip`. `named` is whether
/// `[debug] tls_cert_file` names it, which decides the fix. A certificate that cannot be parsed
/// gets none, because `rustls` already loaded it.
fn warnings(der: &[u8], now: SystemTime, ip: IpAddr, path: &Path, named: bool) -> Vec<String> {
    let Ok((_, parsed)) = X509Certificate::from_der(der) else {
        return Vec::new();
    };
    let shown = path.display();
    let fix = if named {
        "To fix it, set `[debug] tls_cert_file` and `tls_key_file` to a valid certificate for this \
         address and its key."
            .to_owned()
    } else {
        format!(
            "To fix it, delete `{shown}` and its key, and `nvs debug` creates a new certificate \
             when it starts."
        )
    };
    let mut warnings = Vec::new();
    let not_after = parsed.validity().not_after.timestamp();
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    });
    if not_after < now {
        warnings.push(format!(
            "the certificate `{shown}` expired on {}. Browsers do not accept it. {fix}",
            when(not_after)
        ));
    } else if not_after - now < EXPIRES_SOON {
        warnings.push(format!(
            "the certificate `{shown}` expires on {}. Browsers stop accepting it then. {fix}",
            when(not_after)
        ));
    }
    if !ip.is_unspecified() {
        let mut names = Vec::new();
        let mut covers = false;
        if let Ok(Some(alternatives)) = parsed.subject_alternative_name() {
            for name in &alternatives.value.general_names {
                match name {
                    GeneralName::DNSName(dns) => names.push((*dns).to_owned()),
                    GeneralName::IPAddress(bytes) => {
                        let address = match bytes.len() {
                            4 => <[u8; 4]>::try_from(*bytes).ok().map(IpAddr::from),
                            16 => <[u8; 16]>::try_from(*bytes).ok().map(IpAddr::from),
                            _ => None,
                        };
                        if let Some(address) = address {
                            covers |= address == ip;
                            names.push(address.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        if !covers {
            let listed = if names.is_empty() {
                "no host name and no address".to_owned()
            } else {
                names.join(", ")
            };
            warnings.push(format!(
                "the certificate `{shown}` is for {listed}. The viewer listens on {ip}, so a \
                 browser that opens that address shows a warning. {fix}"
            ));
        }
    }
    warnings
}

/// `seconds` after 1970 as `2026-11-01 at 00:00 UTC`, or the bare number for a time outside the
/// years -9999 to 9999.
fn when(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).map_or_else(
        |_| seconds.to_string(),
        |at| at.strftime("%Y-%m-%d at %H:%M UTC").to_string(),
    )
}

/// The most sign-ins `GET /api/sign-ins` lists, the newest first.
pub(crate) const SIGN_INS_MAX: i64 = 50;

/// The longest user agent a sign-in keeps, in bytes. A longer one is cut at a character boundary.
const USER_AGENT_MAX: usize = 256;

/// Opens the spool for the service's own lines, the sign-ins, whether or not `[debug] store` is
/// on, because the service reads that spool already. Spends one small sealed file per sign-in,
/// under the default `[debug] spool_max`.
pub(crate) fn open_sign_in_log() {
    nvs_runtime::spool::open_server_log(Some(nvs_runtime::spool::Store {
        spool_max: nvs_config::defaults::DEBUG_SPOOL_MAX,
        development: false,
        body_max: nvs_config::defaults::LIMITS_REQUEST_BODY,
        capture: None,
    }));
}

/// Logs one sign-in to the viewer with the token: a `log` line from the `viewer` source, with
/// the address it came from and its user agent. The token is never in it.
pub(crate) fn signed_in(peer: Option<SocketAddr>, user_agent: Option<&str>) {
    let mut fields = serde_json::Map::new();
    fields.insert(
        "address".to_owned(),
        peer.map_or(serde_json::Value::Null, |peer| peer.ip().to_string().into()),
    );
    let agent = user_agent.map(|agent| {
        let mut end = agent.len().min(USER_AGENT_MAX);
        while !agent.is_char_boundary(end) {
            end -= 1;
        }
        agent[..end].to_owned()
    });
    fields.insert(
        "user_agent".to_owned(),
        agent.map_or(serde_json::Value::Null, serde_json::Value::String),
    );
    nvs_runtime::spool::server_log(
        nvs_runtime::spool::LogSource::Viewer,
        "info",
        "A browser signed in to the debug viewer with the token.",
        fields,
    );
}

/// One sign-in as `GET /api/sign-ins` lists it.
#[derive(serde::Serialize)]
struct SignIn {
    at_us: i64,
    address: Option<String>,
    user_agent: Option<String>,
}

/// `GET /api/sign-ins`: the newest [`SIGN_INS_MAX`] sign-ins, the newest first, read from the
/// server log rows of the `viewer` source on the `logs_origin` index.
pub(crate) fn sign_ins(api: &super::api::Api, query: Option<&str>) -> (hyper::StatusCode, Vec<u8>) {
    if query.is_some_and(|query| !query.is_empty()) {
        return super::api::error(
            hyper::StatusCode::BAD_REQUEST,
            "This endpoint reads no query.",
        );
    }
    super::api::answer(api.read(|db| {
        let mut statement = db.prepare_cached(
            "SELECT at_us, json_extract(fields, '$.address'), json_extract(fields, '$.user_agent') \
             FROM logs WHERE origin = 'viewer' \
             ORDER BY at_us DESC, id DESC LIMIT ?1",
        )?;
        statement
            .query_map([SIGN_INS_MAX], |row| {
                Ok(SignIn {
                    at_us: row.get(0)?,
                    address: row.get(1)?,
                    user_agent: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
    }))
}

/// Print your public debug key. The first run creates your key pair.
///
/// A server lets you read its debug records when its `nvs.toml` lists your public key under
/// `[debug.remote] keys`. This command prints that key, such as `ed25519:AbC...=`. Add it to
/// the project's `nvs.toml` with your name.
///
/// The first run saves the key pair in the file `debug-key.pem` in your own Novis folder. This
/// folder is `%APPDATA%\nvs` on Windows and `~/Library/Application Support/nvs` on macOS. On
/// Linux, it is `$XDG_CONFIG_HOME/nvs`, or `~/.config/nvs` when that variable is not set. Only
/// your account can read the file. Every later run prints the same key.
///
/// The public key is not a secret, so you can commit it. Keep the file `debug-key.pem` private.
/// Your own `nvs debug` uses it when it connects to a server.
#[derive(clap::Args)]
pub(crate) struct KeyArgs {}

impl KeyArgs {
    /// Prints the public key, and creates the key pair when there is none.
    pub(crate) fn run(self) -> std::process::ExitCode {
        let Some(folder) = nvs_config::data::developer() else {
            eprintln!(
                "error: `nvs debug key` cannot find your configuration folder. Set `APPDATA` on \
                 Windows, or `HOME` on macOS and Linux."
            );
            return std::process::ExitCode::FAILURE;
        };
        match developer_key(&folder) {
            Ok((pair, made)) => {
                let Ok(public) = <[u8; 32]>::try_from(pair.public_key_raw()) else {
                    eprintln!(
                        "error: the key in `{}` is not an Ed25519 key",
                        folder.display()
                    );
                    return std::process::ExitCode::FAILURE;
                };
                println!("{}", nvs_config::debug_remote::spell_key(&public));
                if made {
                    eprintln!(
                        "note: your key is saved in `{}`. Add the line above to `[debug.remote] \
                         keys` in the project's `nvs.toml`, with your name.",
                        folder.join(nvs_config::data::DEVELOPER_KEY).display()
                    );
                }
                std::process::ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("error: {message}");
                std::process::ExitCode::FAILURE
            }
        }
    }
}

/// The developer's Ed25519 key pair in `folder`, and whether this call created it. The first call
/// creates the folder privately and the file only this account can read. A file another run
/// created in the same moment is read, never replaced.
pub(crate) fn developer_key(folder: &Path) -> Result<(rcgen::KeyPair, bool), String> {
    let path = folder.join(nvs_config::data::DEVELOPER_KEY);
    match std::fs::read_to_string(&path) {
        Ok(pem) => return read_developer_key(&pem, &path).map(|pair| (pair, false)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("cannot read your key `{}`: {err}", path.display())),
    }
    nvs_config::data::create_private_root(folder)
        .map_err(|err| format!("cannot create the folder `{}`: {err}", folder.display()))?;
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)
        .map_err(|err| format!("cannot create a key: {err}"))?;
    match create_private_new(&path, pair.serialize_pem().as_bytes()) {
        Ok(()) => Ok((pair, true)),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let pem = std::fs::read_to_string(&path)
                .map_err(|err| format!("cannot read your key `{}`: {err}", path.display()))?;
            read_developer_key(&pem, &path).map(|pair| (pair, false))
        }
        Err(err) => Err(format!("cannot write your key `{}`: {err}", path.display())),
    }
}

/// The Ed25519 key pair in the PEM text `pem` from `path`.
pub(crate) fn read_developer_key(pem: &str, path: &Path) -> Result<rcgen::KeyPair, String> {
    rcgen::KeyPair::from_pem(pem)
        .ok()
        .filter(|pair| pair.is_compatible(&rcgen::PKCS_ED25519))
        .ok_or_else(|| {
            format!(
                "`{}` is not an Ed25519 key. Move the file away, and run `nvs debug key` again to \
                 create a new key.",
                path.display()
            )
        })
}

/// Writes `bytes` to the new file `path`, which only this account can read on Unix and which
/// inherits its folder's private DACL on Windows. `AlreadyExists` when the file exists.
fn create_private_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

/// Print the line that identifies this server's debug certificate.
///
/// Run it on the server. It prints a line such as `fingerprint = "sha256:..."`. Copy the line
/// into this server's `[[debug.server]]` entry in the project's `nvs.toml`. The debug viewer on a
/// developer's machine then connects only to a server with this certificate.
///
/// The certificate is the file in `[debug] tls_cert_file`. Without that setting, Novis creates a
/// certificate in `debug/` in the data folder the first time, and keeps it. A new certificate
/// with the same key keeps the same fingerprint.
///
/// A server with `[debug.remote]` also writes this line to its log when it starts. Read it there
/// when you cannot run a command on the server.
#[derive(clap::Args)]
pub(crate) struct FingerprintArgs {
    /// Print the line for this PEM certificate file instead. You can run it on any machine that
    /// has a copy of the certificate.
    #[arg(long, value_name = "FILE")]
    cert: Option<PathBuf>,
}

impl FingerprintArgs {
    /// Prints the `fingerprint = "sha256:..."` line for the run's `--config` list.
    pub(crate) fn run(self, config: &[PathBuf]) -> std::process::ExitCode {
        let cert = match self.cert {
            Some(cert) => cert,
            None => match remote_cert(config) {
                Ok(cert) => cert,
                Err(Some(message)) => {
                    eprintln!("error: {message}");
                    return std::process::ExitCode::FAILURE;
                }
                Err(None) => return std::process::ExitCode::FAILURE,
            },
        };
        match fingerprint_line(&cert) {
            Ok(line) => {
                println!("{line}");
                std::process::ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("error: {message}");
                std::process::ExitCode::FAILURE
            }
        }
    }
}

/// The certificate file the remote debug service presents under the configuration `config`.
/// `Err(None)` when the configuration's own diagnostic is already printed.
fn remote_cert(config: &[PathBuf]) -> Result<PathBuf, Option<String>> {
    let snapshot = super::snapshot(config).map_err(|_| None)?;
    let debug = snapshot.config.debug.as_ref();
    let named = |key: fn(&nvs_config::tree::Debug) -> Option<&String>| {
        debug.and_then(key).map(PathBuf::from)
    };
    let Some(folder) = nvs_config::data::current() else {
        return Err(Some(
            "`nvs debug fingerprint` needs a data folder, and Novis cannot use one".to_owned(),
        ));
    };
    folder.prepare_spool().map_err(|unusable| {
        Some(format!(
            "`nvs debug fingerprint` cannot use the data folder: {}",
            unusable.reason()
        ))
    })?;
    let (cert, _) = remote_files(
        named(|debug| debug.tls_cert_file.as_ref()).as_deref(),
        named(|debug| debug.tls_key_file.as_ref()).as_deref(),
        folder,
    )
    .map_err(Some)?;
    Ok(cert)
}

/// The certificate and key files the remote debug service presents: the pair `[debug]
/// tls_cert_file` and `tls_key_file` name where both exist, and otherwise the data folder's own
/// pair ([`nvs_config::data::Folder::remote_secrets`]), created the first time.
pub(crate) fn remote_files(
    cert: Option<&Path>,
    key: Option<&Path>,
    folder: &nvs_config::data::Folder,
) -> Result<(PathBuf, PathBuf), String> {
    if let (Some(cert), Some(key)) = (given(cert, "tls_cert_file"), given(key, "tls_key_file")) {
        return Ok((cert, key));
    }
    let [cert, key] = folder.remote_secrets();
    if !cert.exists() || !key.exists() {
        generate_remote(&cert, &key)?;
    }
    Ok((cert, key))
}

/// A self-signed certificate with an empty subject and no names, and its key, written to `cert`
/// and `key`. A developer's viewer checks it by its fingerprint alone, and a certificate with no
/// text in it gives a scan nothing to search for.
fn generate_remote(cert: &Path, key: &Path) -> Result<(), String> {
    let failed = |err: rcgen::Error| format!("cannot create the remote debug certificate: {err}");
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(failed)?;
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).map_err(failed)?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    let made = params.self_signed(&pair).map_err(failed)?;
    write_private(key, pair.serialize_pem().as_bytes())?;
    write_private(cert, made.pem().as_bytes())
}

/// The SHA-256 of `cert`'s SubjectPublicKeyInfo, tag and length included, which a fingerprint
/// names. A certificate renewed with the same key has the same one.
pub(crate) fn spki_sha256(cert: &CertificateDer<'_>) -> Result<[u8; 32], String> {
    use sha2::{Digest as _, Sha256};
    let (_, parsed) = X509Certificate::from_der(cert.as_ref())
        .map_err(|err| format!("the certificate cannot be read: {err}"))?;
    Ok(Sha256::digest(parsed.public_key().raw).into())
}

/// One `[debug.remote] keys` entry, read: the name the audit log writes and the public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) key: [u8; 32],
}

/// The keys of `remote`, read. A key that cannot be read is left out, which only a block the
/// configuration crate did not check can hold.
pub(crate) fn listed(remote: &nvs_config::tree::DebugRemote) -> Vec<Listed> {
    remote
        .keys
        .iter()
        .filter_map(|entry| {
            Some(Listed {
                name: entry.name.clone()?,
                key: nvs_config::debug_remote::public_key(entry.key.as_deref()?).ok()?,
            })
        })
        .collect()
}

/// Who may connect to the remote debug service, and the connections open now
/// (`rule:testing/a-server-is-reached-by-listed-keys-only`).
///
/// The handshake's [`Verifier`] and the listener read the same keys. [`Gate::replace`] puts a
/// reloaded list in, and shuts the socket of every open connection whose key is no longer on it,
/// which ends its thread's next read or write. A connection is entered after its handshake, under
/// the same lock the sweep takes, and checks its key again there, so a key removed in that moment
/// is never missed.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    keys: parking_lot::RwLock<Arc<[Listed]>>,
    open: parking_lot::Mutex<Vec<(u64, [u8; 32], std::net::TcpStream)>>,
    next: std::sync::atomic::AtomicU64,
}

impl Gate {
    pub(crate) fn new(keys: Vec<Listed>) -> Self {
        Self {
            keys: parking_lot::RwLock::new(keys.into()),
            ..Self::default()
        }
    }

    /// The name `key` is listed under. Every listed key is compared in full, in time that does not
    /// depend on which one matches or where a key differs.
    pub(crate) fn name_of(&self, key: &[u8; 32]) -> Option<String> {
        let keys = Arc::clone(&self.keys.read());
        let mut found = None;
        for listed in keys.iter() {
            let differs = listed
                .key
                .iter()
                .zip(key)
                .fold(0u8, |acc, (x, y)| acc | (x ^ y));
            if differs == 0 {
                found = Some(&listed.name);
            }
        }
        found.cloned()
    }

    /// Puts `keys` in, and ends every open connection whose key is not among them.
    pub(crate) fn replace(&self, keys: Vec<Listed>) {
        *self.keys.write() = keys.into();
        let open = self.open.lock();
        for (_, key, stream) in open.iter() {
            if self.name_of(key).is_none() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    /// Enters the connection over `stream` that presented `key`, and the name it is listed
    /// under. `None` when the key is not listed now. The entry leaves when the value is dropped.
    pub(crate) fn enter(
        self: &Arc<Self>,
        key: [u8; 32],
        stream: std::net::TcpStream,
    ) -> Option<(Entered, String)> {
        let mut open = self.open.lock();
        let name = self.name_of(&key)?;
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        open.push((id, key, stream));
        Some((
            Entered {
                gate: Arc::clone(self),
                id,
            },
            name,
        ))
    }

    /// How many connections are open.
    #[cfg(test)]
    fn open(&self) -> usize {
        self.open.lock().len()
    }
}

/// One open remote connection in its [`Gate`], removed when dropped.
pub(crate) struct Entered {
    gate: Arc<Gate>,
    id: u64,
}

impl Drop for Entered {
    fn drop(&mut self) {
        self.gate.open.lock().retain(|(id, _, _)| *id != self.id);
    }
}

/// The Ed25519 public key of the client certificate `cert`, or `None` for any other certificate.
/// Every other field of the certificate is ignored: the key is the identity.
pub(crate) fn client_key(cert: &CertificateDer<'_>) -> Option<[u8; 32]> {
    let (_, parsed) = X509Certificate::from_der(cert.as_ref()).ok()?;
    let public = parsed.public_key();
    if public.algorithm.algorithm.to_id_string() != ED25519_OID {
        return None;
    }
    <[u8; 32]>::try_from(&*public.subject_public_key.data).ok()
}

/// The object identifier of Ed25519 (RFC 8410).
const ED25519_OID: &str = "1.3.101.112";

/// The client verifier of the remote service: a certificate passes when its Ed25519 key is listed
/// in its [`Gate`]. Each refusal is the same `rustls::Error::General`, which `rustls` ends with the
/// alert `handshake_failure`, so a client learns nothing from which check failed. A client that
/// sends no certificate gets `certificate_required`, which TLS 1.3 requires, and that tells it
/// only what it already knows.
#[derive(Debug)]
struct Verifier {
    gate: Arc<Gate>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

/// The one error every refusal of [`Verifier`] returns.
fn refused() -> rustls::Error {
    rustls::Error::General("refused".to_owned())
}

impl rustls::server::danger::ClientCertVerifier for Verifier {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        let key = client_key(end_entity).ok_or_else(refused)?;
        if self.gate.name_of(&key).is_some() {
            return Ok(rustls::server::danger::ClientCertVerified::assertion());
        }
        PRESENTED.set(Some(key));
        Err(refused())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(refused())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
            .map_err(|_| refused())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        vec![rustls::SignatureScheme::ED25519]
    }
}

/// The remote service's TLS configuration: TLS 1.3 alone, the certificate `cert` with its key
/// `key`, and a client certificate whose key `gate` lists. No session is resumed, so every
/// connection presents its key again.
///
/// **No ALPN protocol is set, so a client's offer is ignored.** The developer's client offers
/// [`nvs_config::debug_remote::ALPN`] for a proxy on port 443 to route by, and the proxy reads it
/// from the ClientHello. Answering it would only add a refusal: a scanner that offers `h2` would get
/// `no_application_protocol`, a second alert beside the one every refused handshake ends with.
pub(crate) fn remote_config(
    cert: &Path,
    key: &Path,
    gate: Arc<Gate>,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let chain = chain(&read(cert, "tls_cert_file")?, cert)?;
    let private = private_key(&read(key, "tls_key_file")?, key)?;
    let provider = nvs_host::tls::provider();
    let verifier = Arc::new(Verifier {
        gate,
        algorithms: provider.signature_verification_algorithms,
    });
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|err| err.to_string())?
        .with_client_cert_verifier(verifier)
        .with_single_cert(chain, private)
        .map_err(|err| unusable(&err, cert, key))?;
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    Ok(Arc::new(config))
}

/// The fingerprint, `sha256:<base64>`, of the certificate the remote service presents under
/// `debug`, created the first time.
pub(crate) fn remote_fingerprint(
    debug: &nvs_config::tree::Debug,
    folder: &nvs_config::data::Folder,
) -> Result<String, String> {
    folder.prepare_spool().map_err(|unusable| {
        format!(
            "the remote debug service cannot use the data folder: {}",
            unusable.reason()
        )
    })?;
    let (cert, _) = remote_files(
        debug.tls_cert_file.as_ref().map(Path::new),
        debug.tls_key_file.as_ref().map(Path::new),
        folder,
    )?;
    fingerprint(&cert)
}

/// The `fingerprint = "sha256:..."` line of the first certificate in the PEM file `cert`.
pub(crate) fn fingerprint_line(cert: &Path) -> Result<String, String> {
    Ok(format!("fingerprint = \"{}\"", fingerprint(cert)?))
}

/// The fingerprint, `sha256:<base64>`, of the first certificate in the PEM file `cert`.
fn fingerprint(cert: &Path) -> Result<String, String> {
    let pem = read(cert, "tls_cert_file")?;
    let hash = spki_sha256(&chain(&pem, cert)?[0])?;
    Ok(nvs_config::debug_remote::spell_fingerprint(&hash))
}

std::thread_local! {
    /// The Ed25519 key of the last certificate [`Verifier`] refused on this thread. The handshake
    /// runs on its connection's own thread, so the listener reads here the key its failed
    /// handshake presented ([`presented`]).
    static PRESENTED: std::cell::Cell<Option<[u8; 32]>> = const { std::cell::Cell::new(None) };
}

/// The key the failed handshake on this thread presented and the verifier refused, taken once.
pub(crate) fn presented() -> Option<[u8; 32]> {
    PRESENTED.take()
}

/// What a `remote` log record says happened.
pub(crate) enum Remote<'a> {
    /// A connection whose key is listed under this name passed its handshake.
    Connected(&'a str),
    /// The connection with this name ended.
    Ended(&'a str),
    /// A handshake presented this key, which no entry lists, and `skipped` such handshakes
    /// before it were not written.
    Refused(&'a [u8; 32], u64),
    /// The key with this name armed the capture with this id and this scope.
    Armed(&'a str, &'a str, &'a str),
    /// The capture with this id, armed by the key with this name, ended for this reason.
    CaptureEnded(&'a str, &'a str, &'a str),
}

/// Writes one `remote` log record: a `log` line from the `remote` source, with the key's name or,
/// for a refused key, the key itself, and the address it came from.
pub(crate) fn remote_log(event: &Remote<'_>, peer: Option<SocketAddr>) {
    let mut fields = serde_json::Map::new();
    let (level, message) = match event {
        Remote::Connected(name) => {
            fields.insert("key".to_owned(), (*name).into());
            (
                "info",
                format!("`{name}` connected to the remote debug service."),
            )
        }
        Remote::Ended(name) => {
            fields.insert("key".to_owned(), (*name).into());
            (
                "info",
                format!("`{name}` disconnected from the remote debug service."),
            )
        }
        Remote::Armed(name, id, scope) => {
            fields.insert("key".to_owned(), (*name).into());
            fields.insert("capture".to_owned(), (*id).into());
            fields.insert("scope".to_owned(), (*scope).into());
            ("info", format!("`{name}` armed the capture `{id}`."))
        }
        Remote::CaptureEnded(name, id, end) => {
            fields.insert("key".to_owned(), (*name).into());
            fields.insert("capture".to_owned(), (*id).into());
            fields.insert("end".to_owned(), (*end).into());
            (
                "info",
                format!("The capture `{id}` of `{name}` ended: {end}."),
            )
        }
        Remote::Refused(key, skipped) => {
            fields.insert(
                "presented".to_owned(),
                nvs_config::debug_remote::spell_key(key).into(),
            );
            fields.insert("skipped".to_owned(), (*skipped).into());
            (
                "warning",
                "A key that `[debug.remote] keys` does not list tried to connect to the remote \
                 debug service."
                    .to_owned(),
            )
        }
    };
    fields.insert(
        "address".to_owned(),
        peer.map_or(serde_json::Value::Null, |peer| peer.ip().to_string().into()),
    );
    nvs_runtime::spool::server_log(
        nvs_runtime::spool::LogSource::Remote,
        level,
        &message,
        fields,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-01 at 00:00 UTC.
    const EXPIRY: u64 = 1_793_491_200;

    /// A reload that removes a key shuts the socket of its open connection, and keeps the other
    /// key's open. A connection is gone from the gate once its entry is dropped.
    #[test]
    fn remote_debug_listed_keys_only_a_removed_key_ends_its_connection() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a listener");
        let addr = listener.local_addr().expect("its address");
        let pair = || {
            let client = std::net::TcpStream::connect(addr).expect("it accepts");
            let (served, _) = listener.accept().expect("the connection");
            (client, served)
        };
        let (ana, bo) = ([1u8; 32], [2u8; 32]);
        let listed = |name: &str, key| Listed {
            name: name.to_owned(),
            key,
        };
        let gate = Arc::new(Gate::new(vec![listed("ana", ana), listed("bo", bo)]));
        assert_eq!(gate.name_of(&bo).as_deref(), Some("bo"));
        assert_eq!(gate.name_of(&[3u8; 32]), None);
        let (mut ana_client, ana_served) = pair();
        let (bo_client, bo_served) = pair();
        let (ana_entry, name) = gate.enter(ana, ana_served).expect("ana is listed");
        assert_eq!(name, "ana");
        let (bo_entry, _) = gate.enter(bo, bo_served).expect("bo is listed");
        assert_eq!(gate.open(), 2);

        gate.replace(vec![listed("bo", bo)]);
        let mut byte = [0u8; 1];
        ana_client
            .set_read_timeout(Some(std::time::Duration::from_secs(60)))
            .expect("a timeout is set");
        use std::io::Read as _;
        assert!(
            ana_client.read(&mut byte).is_ok_and(|read| read == 0)
                || ana_client.read(&mut byte).is_err(),
            "the removed key's socket is shut"
        );
        assert!(
            gate.enter(ana, bo_client).is_none(),
            "a removed key is not entered"
        );
        drop(ana_entry);
        assert_eq!(gate.open(), 1, "bo's connection stays");
        drop(bo_entry);
        assert_eq!(gate.open(), 0);
    }

    /// A certificate for `names` that expires on 2026-11-01: its DER, its PEM and its key's PEM.
    fn made(names: &[&str]) -> (Vec<u8>, String, String) {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = rcgen::CertificateParams::new(
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("valid names");
        params.not_after = rcgen::date_time_ymd(2026, 11, 1);
        let cert = params.self_signed(&key).expect("a certificate");
        (cert.der().to_vec(), cert.pem(), key.serialize_pem())
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(seconds)
    }

    const BOUND: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

    #[test]
    fn a_certificate_that_has_expired_gets_a_warning_with_its_date() {
        let (der, _, _) = made(&["localhost", "192.0.2.1"]);
        let path = Path::new("viewer.crt");
        let found = warnings(&der, at(EXPIRY + 28 * 86_400), BOUND, path, true);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("expired on 2026-11-01 at 00:00 UTC"),
            "{found:?}"
        );
        assert!(found[0].contains("`[debug] tls_cert_file`"), "{found:?}");
    }

    #[test]
    fn a_certificate_that_expires_within_14_days_gets_a_warning_with_its_date() {
        let (der, _, _) = made(&["localhost", "192.0.2.1"]);
        let path = Path::new("viewer.crt");
        let found = warnings(&der, at(EXPIRY - 7 * 86_400), BOUND, path, false);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("expires on 2026-11-01 at 00:00 UTC"),
            "{found:?}"
        );
        assert!(found[0].contains("delete `viewer.crt`"), "{found:?}");
    }

    #[test]
    fn a_certificate_not_for_the_bound_address_gets_a_warning_with_its_names() {
        let (der, _, _) = made(&["localhost", "example.com", "192.0.2.9"]);
        let path = Path::new("viewer.crt");
        let found = warnings(&der, at(EXPIRY - 30 * 86_400), BOUND, path, true);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("is for localhost, example.com, 192.0.2.9"),
            "{found:?}"
        );
        assert!(found[0].contains("listens on 192.0.2.1"), "{found:?}");
    }

    #[test]
    fn a_valid_certificate_for_the_bound_address_gets_no_warning() {
        let (der, _, _) = made(&["localhost", "192.0.2.1"]);
        let path = Path::new("viewer.crt");
        let soon = at(EXPIRY - 30 * 86_400);
        assert_eq!(
            warnings(&der, soon, BOUND, path, true),
            Vec::<String>::new()
        );
        // An unspecified bind is every address, so no name is checked.
        let (der, _, _) = made(&["localhost"]);
        let any = IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED);
        assert_eq!(warnings(&der, soon, any, path, true), Vec::<String>::new());
    }

    #[test]
    fn a_named_file_that_does_not_exist_names_the_fix() {
        let cert = missing(Path::new("gone.crt"), "tls_cert_file");
        assert!(
            cert.contains("`[debug] tls_cert_file` is `gone.crt`"),
            "{cert}"
        );
        assert!(cert.contains("browsers show a warning"), "{cert}");
        let token = missing(Path::new("gone.token"), "token_file");
        assert!(token.contains("the token file it created"), "{token}");
    }

    #[test]
    fn each_load_failure_names_the_file_and_its_fix() {
        let cert = Path::new("viewer.crt");
        let key = Path::new("viewer.key");
        let err = chain(b"not a certificate", cert).expect_err("no certificate");
        assert!(
            err.contains("`viewer.crt` contains no certificate"),
            "{err}"
        );
        assert!(err.contains("`[debug] tls_cert_file`"), "{err}");

        let err = private_key(b"not a key", key).expect_err("no key");
        assert!(
            err.contains("`viewer.key` contains no private key"),
            "{err}"
        );
        assert!(err.contains("`[debug] tls_key_file`"), "{err}");

        let encrypted = "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIB\n\
                         -----END ENCRYPTED PRIVATE KEY-----\n";
        let err = private_key(encrypted.as_bytes(), key).expect_err("encrypted");
        assert!(err.contains("encrypted with a password"), "{err}");
        assert!(
            err.contains("`openssl pkey -in viewer.key -out plain.pem`"),
            "{err}"
        );
        let legacy = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\
                      -----END RSA PRIVATE KEY-----\n";
        assert!(private_key(legacy.as_bytes(), key).is_err());

        let (_, one_pem, _) = made(&["localhost"]);
        let (_, _, other_key) = made(&["localhost"]);
        let err = build(
            chain(one_pem.as_bytes(), cert).expect("a chain"),
            private_key(other_key.as_bytes(), key).expect("a key"),
            cert,
            key,
        )
        .expect_err("the key is another certificate's");
        assert!(
            err.contains("the key `viewer.key` does not belong to the certificate `viewer.crt`"),
            "{err}"
        );

        let (_, pem, own_key) = made(&["localhost"]);
        assert!(
            build(
                chain(pem.as_bytes(), cert).expect("a chain"),
                private_key(own_key.as_bytes(), key).expect("a key"),
                cert,
                key,
            )
            .is_ok()
        );
    }
}
