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

/// The token one service serves with, the cookie that carries it, and off loopback the TLS
/// configuration.
pub(crate) struct Secure {
    tls: Option<Arc<rustls::ServerConfig>>,
    token: String,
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
        let token = token(listen, &own_token)?;
        // `__Host-` makes the browser keep the cookie only when it is `Secure`, so it needs TLS.
        // A browser sends a loopback cookie to every port of the address, so the port is in its
        // name, and two services on one address do not replace each other's cookie.
        let cookie = match tls {
            Some(_) => "__Host-nvs-debug".to_owned(),
            None => format!("nvs-debug-{}", addr.port()),
        };
        Ok(Self { tls, token, cookie })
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
    pub(crate) fn set_cookie(&self, token: &str) -> String {
        let secure = if self.tls.is_some() { " Secure;" } else { "" };
        format!(
            "{}={token}; Path=/;{secure} HttpOnly; SameSite=Strict",
            self.cookie
        )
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

/// The token `[debug] token_file` names, or the generated file `own`, created the first time
/// ([`nvs_config::viewer::token`]). A named file that does not exist is a warning here.
/// `nvs debug link` and the language server read it the same way, so every link is the one the
/// service admits.
pub(crate) fn token(listen: &Listen, own: &Path) -> Result<String, String> {
    nvs_config::viewer::token(given(listen.token.as_deref(), "token_file").as_deref(), own)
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
fn generate(cert: &Path, key: &Path, ip: IpAddr) -> Result<(), String> {
    let mut names = vec!["localhost".to_owned()];
    if !ip.is_unspecified() {
        names.push(ip.to_string());
    }
    let made = rcgen::generate_simple_self_signed(names)
        .map_err(|err| format!("cannot create the debug viewer's certificate: {err}"))?;
    write_private(key, made.signing_key.serialize_pem().as_bytes())?;
    write_private(cert, made.cert.pem().as_bytes())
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
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|err| err.to_string())?
    .with_no_client_auth()
    .with_single_cert(chain, private)
    .map_err(|err| match err {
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
    })?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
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

/// `seconds` after 1970 as `2026-11-01 at 00:00 UTC`.
fn when(seconds: i64) -> String {
    let (year, month, day) = crate::telemetry::civil(seconds.div_euclid(86_400));
    let minutes = seconds.rem_euclid(86_400) / 60;
    format!(
        "{year:04}-{month:02}-{day:02} at {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-01 at 00:00 UTC.
    const EXPIRY: u64 = 1_793_491_200;

    /// A certificate for `names` that expires on 2026-11-01: its DER, its PEM and its key's PEM.
    fn made(names: &[&str]) -> (Vec<u8>, String, String) {
        let key = rcgen::KeyPair::generate().expect("a key");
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
