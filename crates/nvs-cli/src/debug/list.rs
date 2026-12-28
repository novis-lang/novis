//! `nvs debug list`: every running `nvs debug` of the user, each with a link its service admits
//! (`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`).
//!
//! It is the one reader that decides what runs, and the editor runs it. It reads the entries under
//! [`nvs_config::viewer::services`] through [`nvs_config::viewer::live`], which deletes every entry
//! whose lock is free. **Each link is checked before it is listed:** the entry's data folder
//! passes the ownership check `prepare_spool` makes, its token is read from the file the entry
//! names, and one `GET /api/service` under the embed prefix, which carries the token in its path,
//! must answer that data folder within [`PATIENCE`]. A service that does not answer in time,
//! refuses the token or answers another data folder is left out. An entry off loopback is reached
//! over TLS and verified against the certificate in its data folder's `debug/`. An entry with
//! `[debug] url` is linked at that URL, and checked at its bound address.
//!
//! **The working directory's `[debug] url` is checked too** when no listed entry names it, because
//! a service in a container writes its entry inside the container. Its token is the file
//! `[debug] token_file` names. An `https` URL is verified by the web's certificate authorities or
//! against `[debug] tls_cert_file` when that names a readable file, and the token is sent only once
//! the certificate verifies. An `http` URL gets the token only when its host is a loopback address,
//! because the editor runs this command in any project it opens, and a cloned project's `nvs.toml`
//! could name another computer. It is listed with `source: "config"`. Without a readable token file,
//! with a certificate that does not verify, or with `http` to another computer, it is listed with
//! `checked: false` and no token. A
//! service that does not answer is left out.
//!
//! `--json` prints an array of objects with `url`, `embed`, `project`, `data`, `source` (`entry`
//! or `config`) and `checked`. A row with `checked: false` has `embed`, `project` and `data` null.
//!
//! **What it spends:** one directory read, one lock probe per entry, one local HTTP request per
//! running service and one more for the configuration's URL, each on a thread of its own, so the
//! command waits at most [`PATIENCE`] for each step.

use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use nvs_config::viewer::{EMBED, Entry, PublicUrl};

/// How long the check of one service waits for each step: the connection, the request and the
/// answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// The most bytes of an answer to `GET /api/service` that are read.
const ANSWER_MAX: u64 = 64 * 1024;

/// List every running `nvs debug` of your user account, with the link to its debug viewer.
///
/// Each line has the link and the project folder of one service. The link contains the token
/// that opens the viewer. Each link is tested before it is printed, so every link works.
///
/// A service is not listed when it does not answer within 2 seconds.
///
/// When `[debug] url` is set in this folder's `nvs.toml`, the command tests that address too. Use
/// this for a service in a container. The token is sent there only when the address is on this
/// computer, or when it uses `https` with a valid certificate.
#[derive(clap::Args)]
pub(crate) struct Args {
    /// Print one JSON array. Each object has `url`, `embed`, `project`, `data`, `source` and
    /// `checked`. `embed` is the link an editor shows inside its own window.
    #[arg(long)]
    json: bool,
}

/// One row of the list.
pub(crate) struct Service {
    /// The link, with the token when the row is checked.
    pub(crate) url: String,
    /// The link an editor frames, when the row is checked.
    embed: Option<String>,
    /// The project and the data folder the service answered or its entry names.
    pub(crate) project: Option<PathBuf>,
    data: Option<PathBuf>,
    /// `entry` or `config`.
    pub(crate) source: &'static str,
    /// Whether the service answered the token.
    pub(crate) checked: bool,
    /// `[debug] url`'s origin, when the service has one.
    public: Option<String>,
    /// The address its entry says it listens on.
    listen: Option<SocketAddr>,
}

impl Service {
    /// A link that signs in one browser of this account, once and for a minute, with no token in it
    /// ([`super::sign_in`]). `None` where the service makes no code: it cannot tell the account of
    /// this command's connection, or its browsers reach it at `[debug] url`, through a proxy or a
    /// published port that hides their account.
    pub(crate) fn sign_in_link(&self) -> Option<String> {
        if self.public.is_some() {
            return None;
        }
        let (origin, token) = self.url.split_once("/?token=")?;
        let listen = self.listen?;
        let folder = nvs_config::data::Folder::new(self.data.clone()?);
        let scheme = origin.split_once("://")?.0;
        let body = ask(listen, &folder, |authority| {
            format!(
                "POST {EMBED}{token}/api/sign-in-code HTTP/1.1\r\nHost: {authority}\r\n\
                 Origin: {scheme}://{authority}\r\nContent-Type: application/json\r\n\
                 Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            )
        })?;
        let answer: serde_json::Value = serde_json::from_slice(&body).ok()?;
        Some(format!("{origin}/?once={}", answer["code"].as_str()?))
    }
}

/// What the working directory's configuration says about a service it names with `[debug] url`.
struct Named {
    url: PublicUrl,
    token_file: Option<PathBuf>,
    cert: Option<PathBuf>,
    /// `[tls.client] min_version` is `1.3`.
    lowest_is_1_3: bool,
}

impl Args {
    /// Prints every running service the check admits, then the service the configuration in
    /// `config` names when no entry names it.
    pub(crate) fn run(self, config: &[PathBuf]) -> ExitCode {
        let services = listed(config);
        if self.json {
            let list: Vec<serde_json::Value> = services
                .iter()
                .map(|service| {
                    serde_json::json!({
                        "url": service.url,
                        "embed": service.embed,
                        "project": service.project.as_ref().map(|path| path.to_string_lossy()),
                        "data": service.data.as_ref().map(|path| path.to_string_lossy()),
                        "source": service.source,
                        "checked": service.checked,
                    })
                })
                .collect();
            println!("{}", serde_json::Value::Array(list));
        } else {
            for service in &services {
                match &service.project {
                    Some(project) => println!("{}  {}", service.url, project.display()),
                    None => println!(
                        "{}  (not tested: no token or no trusted certificate)",
                        service.url
                    ),
                }
            }
        }
        if services.is_empty() {
            eprintln!(
                "note: no `nvs debug` is running for your user account. Start it with \
                 `nvs debug`. In development, `nvs serve` starts it."
            );
        }
        ExitCode::SUCCESS
    }
}

/// Every running service the check admits, then the service the configuration in `config` names
/// when no entry names it. `nvs debug open` reads the same rows.
pub(crate) fn listed(config: &[PathBuf]) -> Vec<Service> {
    let entries = nvs_config::viewer::services()
        .map(|dir| nvs_config::viewer::live(&dir))
        .unwrap_or_default();
    let named = named(config);
    let mut services: Vec<Service> = std::thread::scope(|scope| {
        let checks: Vec<_> = entries
            .into_iter()
            .map(|entry| scope.spawn(move || checked(entry)))
            .collect();
        checks
            .into_iter()
            .filter_map(|check| check.join().ok().flatten())
            .collect()
    });
    if let Some(named) = named {
        let origin = named.url.origin();
        if !services
            .iter()
            .any(|service| service.public.as_deref() == Some(origin.as_str()))
            && let Some(service) = configured(&named)
        {
            services.push(service);
        }
    }
    services
}

/// `[debug] url`, `token_file` and `tls_cert_file` of the configuration in `config`, when `url` is
/// set. A configuration that cannot be read has printed its diagnostic, and names nothing.
fn named(config: &[PathBuf]) -> Option<Named> {
    let snapshot = super::snapshot(config).ok()?;
    let request = nvs_config::Request::new(snapshot);
    let url = PublicUrl::parse(&request.get("debug.url")?).ok()?;
    let path = |key: &str| request.get(key).map(PathBuf::from);
    Some(Named {
        url,
        token_file: path("debug.token_file"),
        cert: path("debug.tls_cert_file"),
        lowest_is_1_3: request.get("tls.client.min_version").as_deref() == Some("1.3"),
    })
}

/// `entry` with its links, when its service admits its token and answers its data folder.
fn checked(entry: Entry) -> Option<Service> {
    let folder = nvs_config::data::Folder::new(entry.data.clone());
    folder.prepare_spool().ok()?;
    if !entry.token_file.is_file() {
        return None;
    }
    let token = nvs_config::viewer::read_token(&entry.token_file).ok()?;
    let body = ask(entry.listen, &folder, |authority| {
        service_request(authority, &token)
    })?;
    let answer: serde_json::Value = serde_json::from_slice(&body).ok()?;
    if answer["data"].as_str()? != entry.data.to_string_lossy() {
        return None;
    }
    let origin = entry
        .url
        .clone()
        .unwrap_or_else(|| nvs_config::viewer::origin(entry.listen));
    let (url, embed) = nvs_config::viewer::links_at(&origin, &token);
    Some(Service {
        url,
        embed: Some(embed),
        project: Some(entry.project),
        data: Some(entry.data),
        source: "entry",
        checked: true,
        public: entry.url,
        listen: Some(entry.listen),
    })
}

/// The service `named` names, checked with the token its `token_file` has. `None` when it does not
/// answer, or answers without a data folder.
fn configured(named: &Named) -> Option<Service> {
    let origin = named.url.origin();
    let unchecked = || Service {
        url: format!("{origin}/"),
        embed: None,
        project: None,
        data: None,
        source: "config",
        checked: false,
        public: Some(origin.clone()),
        listen: None,
    };
    let Some(token) = named
        .token_file
        .as_deref()
        .filter(|path| path.is_file())
        .and_then(|path| nvs_config::viewer::read_token(path).ok())
    else {
        return Some(unchecked());
    };
    let target = (named.url.host.as_str(), named.url.port)
        .to_socket_addrs()
        .ok()?
        .next()?;
    // Plain HTTP carries the token in the clear, so it goes only to this computer. A project's
    // `nvs.toml` that names another host over `http` is listed with no token.
    if !named.url.tls && !target.ip().is_loopback() {
        return Some(unchecked());
    }
    let stream = connect(target)?;
    let authority = origin
        .split_once("://")
        .map_or(origin.as_str(), |(_, rest)| rest);
    let request = service_request(authority, &token);
    let answer = if named.url.tls {
        let Some(tls) = web_client(&named.url.host, named.cert.as_deref(), named.lowest_is_1_3)
        else {
            return Some(unchecked());
        };
        let mut tls = rustls::StreamOwned::new(tls, stream);
        // The handshake runs before the request is written, so a certificate that does not verify
        // ends here and the token is never sent.
        while tls.conn.is_handshaking() {
            if tls.conn.complete_io(&mut tls.sock).is_err() {
                return Some(unchecked());
            }
        }
        exchange(tls, &request)?
    } else {
        exchange(stream, &request)?
    };
    let body = ok_body(&answer)?;
    let answer: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let data = PathBuf::from(answer["data"].as_str()?);
    let project = answer["project"].as_str().map(PathBuf::from);
    let (url, embed) = nvs_config::viewer::links_at(&origin, &token);
    Some(Service {
        url,
        embed: Some(embed),
        project,
        data: Some(data),
        source: "config",
        checked: true,
        public: Some(origin),
        listen: None,
    })
}

/// The body of a `200` to the request `write` makes for the host it is given, from the service
/// bound to `listen`. Off loopback the connection is TLS, verified against `folder`'s certificate.
fn ask(
    listen: SocketAddr,
    folder: &nvs_config::data::Folder,
    write: impl Fn(&str) -> String,
) -> Option<Vec<u8>> {
    let target = reachable(listen);
    let stream = connect(target)?;
    let request = write(&target.to_string());
    let answer = if listen.ip().is_loopback() {
        exchange(stream, &request)?
    } else {
        let [cert, _, _] = folder.viewer_secrets();
        let tls = client(&cert, listen.ip())?;
        exchange(rustls::StreamOwned::new(tls, stream), &request)?
    };
    ok_body(&answer)
}

/// A connection to `target`, with [`PATIENCE`] on the connect, every read and every write.
fn connect(target: SocketAddr) -> Option<TcpStream> {
    let stream = TcpStream::connect_timeout(&target, PATIENCE).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    Some(stream)
}

/// `GET /api/service` under the embed prefix with `token`, to the host `authority`. The embed
/// prefix needs no cookie, so the request does not depend on the cookie's name.
fn service_request(authority: &str, token: &str) -> String {
    format!(
        "GET {EMBED}{token}/api/service HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
}

/// The body of `answer` when it is a `200`.
fn ok_body(answer: &[u8]) -> Option<Vec<u8>> {
    let split = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    answer
        .starts_with(b"HTTP/1.1 200 ")
        .then(|| answer[split + 4..].to_vec())
}

/// The address to connect to for a socket bound to `listen`: an unspecified address is reached on
/// loopback.
fn reachable(listen: SocketAddr) -> SocketAddr {
    match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), listen.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), listen.port())
        }
        _ => listen,
    }
}

/// Sends `request` on `stream` and reads the answer to its end, at most [`ANSWER_MAX`] bytes.
fn exchange(mut stream: impl std::io::Read + std::io::Write, request: &str) -> Option<Vec<u8>> {
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    // A TLS peer that closes without `close_notify` still sent the whole answer before it.
    let _ = stream.take(ANSWER_MAX).read_to_end(&mut answer);
    Some(answer)
}

/// A TLS client config that trusts `roots` and speaks `versions`.
fn config(
    roots: rustls::RootCertStore,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> Option<Arc<rustls::ClientConfig>> {
    let config = rustls::ClientConfig::builder_with_provider(nvs_host::tls::provider())
        .with_protocol_versions(versions)
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Arc::new(config))
}

/// A TLS client that trusts the certificate at `cert` alone, for a service bound to `ip`: named
/// `localhost` when `ip` is unspecified, and by its address otherwise. Both ends are Novis, so it
/// speaks TLS 1.3 alone.
fn client(cert: &Path, ip: IpAddr) -> Option<rustls::ClientConnection> {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, ServerName};
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file(cert).ok()?).ok()?;
    let name = if ip.is_unspecified() {
        ServerName::try_from("localhost").ok()?
    } else {
        ServerName::IpAddress(ip.into())
    };
    rustls::ClientConnection::new(config(roots, &[&rustls::version::TLS13])?, name).ok()
}

/// A TLS client for the host `host` that trusts the web's certificate authorities and the
/// certificate at `cert` when it names a readable file. The host may be a proxy, so it speaks
/// TLS 1.2 too, unless `lowest_is_1_3`.
fn web_client(
    host: &str,
    cert: Option<&Path>,
    lowest_is_1_3: bool,
) -> Option<rustls::ClientConnection> {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, ServerName};
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(own) = cert.and_then(|path| CertificateDer::from_pem_file(path).ok()) {
        roots.add(own).ok()?;
    }
    let name = ServerName::try_from(host.to_owned()).ok()?;
    let versions: &[&rustls::SupportedProtocolVersion] = if lowest_is_1_3 {
        &[&rustls::version::TLS13]
    } else {
        rustls::ALL_VERSIONS
    };
    rustls::ClientConnection::new(config(roots, versions)?, name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The TLS version and the key exchange group of a handshake in memory between `client` and a
    /// server for `localhost` that speaks `versions` and has the certificate and key given. `None`
    /// when it failed.
    fn agreed(
        mut client: rustls::ClientConnection,
        versions: &[&'static rustls::SupportedProtocolVersion],
        cert: &rcgen::Certificate,
        key: &rcgen::KeyPair,
    ) -> Option<(rustls::ProtocolVersion, rustls::NamedGroup)> {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
        let config = rustls::ServerConfig::builder_with_provider(nvs_host::tls::provider())
            .with_protocol_versions(versions)
            .expect("the versions")
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .expect("the certificate and its key");
        let mut server = rustls::ServerConnection::new(Arc::new(config)).expect("a server");
        while client.is_handshaking() || server.is_handshaking() {
            let mut sent = Vec::new();
            while client.wants_write() {
                client.write_tls(&mut sent).ok()?;
            }
            let mut sent = sent.as_slice();
            while !sent.is_empty() {
                server.read_tls(&mut sent).ok()?;
                server.process_new_packets().ok()?;
            }
            let mut back = Vec::new();
            while server.wants_write() {
                server.write_tls(&mut back).ok()?;
            }
            let mut back = back.as_slice();
            while !back.is_empty() {
                client.read_tls(&mut back).ok()?;
                client.process_new_packets().ok()?;
            }
        }
        Some((
            client.protocol_version()?,
            client.negotiated_key_exchange_group()?.name(),
        ))
    }

    /// The request to a debug service carries its token, so its key exchange is the hybrid one, as
    /// on every other connection. The service itself is reached over TLS 1.3 alone, and a proxy at
    /// `[debug] url` over TLS 1.2 only where `[tls.client] min_version` allows it.
    #[test]
    fn the_token_travels_over_the_hybrid_key_exchange_and_the_configured_version() {
        use rustls::version::{TLS12, TLS13};
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
            .expect("a name")
            .self_signed(&key)
            .expect("a certificate");
        let dir = nvs_repo::scratch("debug-list-tls");
        let path = dir.join("cert.pem");
        std::fs::write(&path, cert.pem()).expect("the certificate is written");
        let service = || client(&path, IpAddr::V4(Ipv4Addr::UNSPECIFIED)).expect("a client");
        let web = |lowest| web_client("localhost", Some(&path), lowest).expect("a client");
        let hybrid = Some((
            rustls::ProtocolVersion::TLSv1_3,
            rustls::NamedGroup::X25519MLKEM768,
        ));

        assert_eq!(agreed(service(), rustls::ALL_VERSIONS, &cert, &key), hybrid);
        assert_eq!(agreed(service(), &[&TLS12], &cert, &key), None);
        assert_eq!(agreed(web(false), &[&TLS13], &cert, &key), hybrid);
        assert!(agreed(web(false), &[&TLS12], &cert, &key).is_some());
        assert_eq!(agreed(web(true), &[&TLS12], &cert, &key), None);
    }
}
