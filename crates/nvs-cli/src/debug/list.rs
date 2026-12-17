//! `nvs debug list`: every running `nvs debug` of the user, each with a link its service admits
//! (`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`).
//!
//! It is the one reader that decides what runs, and the editor runs it. It reads the entries under
//! [`nvs_config::viewer::services`] through [`nvs_config::viewer::live`], which deletes every entry
//! whose lock is free. **Each link is checked before it is listed:** the entry's data folder
//! passes the ownership check `prepare_spool` makes, its token is read from the file the entry
//! names, and one `GET /api/service` with the token as the cookie must answer that data folder
//! within [`PATIENCE`]. A service that does not answer in time, refuses the token or answers
//! another data folder is left out. An entry off loopback is reached over TLS and verified against
//! the certificate in its data folder's `debug/`.
//!
//! `--json` prints an array of objects with `url`, `embed`, `project`, `data`, `source` (`entry`)
//! and `checked`.
//!
//! **What it spends:** one directory read, one lock probe per entry, and one local HTTP request per
//! running service, each on a thread of its own, so the command waits at most [`PATIENCE`].

use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use nvs_config::viewer::Entry;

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
#[derive(clap::Args)]
pub(crate) struct Args {
    /// Print one JSON array. Each object has `url`, `embed`, `project`, `data`, `source` and
    /// `checked`. `embed` is the link an editor shows inside its own window.
    #[arg(long)]
    json: bool,
}

/// One service that answered its check.
struct Service {
    entry: Entry,
    url: String,
    embed: String,
}

impl Args {
    /// Prints every running service the check admits.
    pub(crate) fn run(self) -> ExitCode {
        let entries = nvs_config::viewer::services()
            .map(|dir| nvs_config::viewer::live(&dir))
            .unwrap_or_default();
        let services: Vec<Service> = std::thread::scope(|scope| {
            let checks: Vec<_> = entries
                .into_iter()
                .map(|entry| scope.spawn(move || checked(entry)))
                .collect();
            checks
                .into_iter()
                .filter_map(|check| check.join().ok().flatten())
                .collect()
        });
        if self.json {
            let list: Vec<serde_json::Value> = services
                .iter()
                .map(|service| {
                    serde_json::json!({
                        "url": service.url,
                        "embed": service.embed,
                        "project": service.entry.project.to_string_lossy(),
                        "data": service.entry.data.to_string_lossy(),
                        "source": "entry",
                        "checked": true,
                    })
                })
                .collect();
            println!("{}", serde_json::Value::Array(list));
        } else {
            for service in &services {
                println!("{}  {}", service.url, service.entry.project.display());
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

/// `entry` with its links, when its service admits its token and answers its data folder.
fn checked(entry: Entry) -> Option<Service> {
    let folder = nvs_config::data::Folder::new(entry.data.clone());
    folder.prepare_spool().ok()?;
    if !entry.token_file.is_file() {
        return None;
    }
    let token =
        nvs_config::viewer::token(Some(&entry.token_file), &entry.token_file).ok()?;
    let body = ask(entry.listen, &token, &folder)?;
    let answer: serde_json::Value = serde_json::from_slice(&body).ok()?;
    if answer["data"].as_str()? != entry.data.to_string_lossy() {
        return None;
    }
    let (url, embed) = nvs_config::viewer::links(entry.listen, &token);
    Some(Service { entry, url, embed })
}

/// The body of a `200` to `GET /api/service` from the service bound to `listen`, with `token` as
/// its cookie. Off loopback the connection is TLS, verified against `folder`'s certificate.
fn ask(listen: SocketAddr, token: &str, folder: &nvs_config::data::Folder) -> Option<Vec<u8>> {
    let target = reachable(listen);
    let stream = TcpStream::connect_timeout(&target, PATIENCE).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    let loopback = listen.ip().is_loopback();
    let cookie = if loopback {
        format!("nvs-debug-{}", listen.port())
    } else {
        "__Host-nvs-debug".to_owned()
    };
    let request = format!(
        "GET /api/service HTTP/1.1\r\nHost: {target}\r\nCookie: {cookie}={token}\r\n\
         Connection: close\r\n\r\n"
    );
    let answer = if loopback {
        exchange(stream, &request)?
    } else {
        let [cert, _, _] = folder.viewer_secrets();
        let tls = client(&cert, listen.ip())?;
        exchange(rustls::StreamOwned::new(tls, stream), &request)?
    };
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

/// A TLS client that trusts the certificate at `cert` alone, for a service bound to `ip`: named
/// `localhost` when `ip` is unspecified, and by its address otherwise.
fn client(cert: &Path, ip: IpAddr) -> Option<rustls::ClientConnection> {
    use rustls::pki_types::pem::PemObject as _;
    use rustls::pki_types::{CertificateDer, ServerName};
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file(cert).ok()?).ok()?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        nvs_host::tls::classical_provider(),
    ))
    .with_safe_default_protocol_versions()
    .ok()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let name = if ip.is_unspecified() {
        ServerName::try_from("localhost").ok()?
    } else {
        ServerName::IpAddress(ip.into())
    };
    rustls::ClientConnection::new(Arc::new(config), name).ok()
}
