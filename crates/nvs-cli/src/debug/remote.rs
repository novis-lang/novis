//! The developer's `nvs debug` as a client to each server the project lists
//! (`rule:testing/the-project-lists-its-debug-servers`,
//! `rule:testing/a-server-is-reached-by-listed-keys-only`).
//!
//! **Each server keeps its records, and this service reads them.** `GET /api/servers` lists the
//! project's `[[debug.server]]` entries and the developer's own ([`super::settings::Own`]). Any
//! other `/api/` route with `remote=<name>` in its query is sent to that server, without the
//! `remote` key, and its answer is passed back as it came. The local side is checked first, as
//! for every route: the token, the `Host` and the `Origin`. `/api/events` is not sent, because a
//! remote server's watermark is read again with `since=`, and the routes that only the local
//! service answers stay local: `/api/servers` and `/api/settings`.
//!
//! **The connection is TLS 1.3 with the developer's key.** The client presents a self-signed
//! certificate around the key `nvs debug key` made ([`Identity`]), with an empty subject, so the
//! server reads only its public key. Nothing here creates the key: a developer without one gets an
//! error that names `nvs debug key`.
//!
//! **The server is checked before any byte of a request is sent.** An entry with a `fingerprint`
//! is checked against it alone ([`Pinned`]), and a server that presents another key never gets a
//! request. The error names the fingerprint the server presented and the place that pins the old
//! one: the file and line of the project's entry, or the developer's own settings. An entry
//! without a fingerprint is checked by the web's certificate authorities (`webpki-roots`) against
//! its host name. There is no "trust it the first time".
//!
//! **A group is read together** (`group=<name>`). `GET /api/requests` reads one page from each
//! server of the group at once, adds `server` to each row, and merges the rows newest first by
//! `start_us`. No row is dropped, so each server's `older` stays its cursor: `before.<name>=<id>`
//! and `since.<name>=<batch>` reach that server as `before` and `since`. `GET /api/captures`
//! merges each server's `armed` and `ended` lists the same way, and `POST /api/captures` arms
//! each server of the group. A server that does not answer is listed under `servers` with
//! `missing` and why, and the rest are still shown. No other route takes a group.
//!
//! **One request, one connection.** Each request opens a connection, sends `Connection: close`
//! and reads the answer to its end, at most [`ANSWER_MAX`] bytes. A connection waits at most
//! [`CONNECT`] to open and [`STALLED`] for each read or write, so a server that went away costs
//! that wait and nothing more. A group's servers are read on one thread each.
//!
//! **What it spends:** the project's entries for the service's life, and the developer's
//! certificate once it is first needed. Per request sent: one TLS connection, its client
//! configuration, and the answer while it is passed on, at most [`ANSWER_MAX`] bytes per server.
//! A group's merge holds one page per server and the merged page. Nothing on any server's request
//! path changes.

use std::io::{self, Read as _, Write as _};
use std::net::{TcpStream, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hyper::header::HeaderValue;
use hyper::{Method, StatusCode};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use serde_json::{Map, Value};

use super::api::error;
use super::settings::{Own, Store};

/// The longest a connection to a server may take to open.
const CONNECT: Duration = Duration::from_secs(5);

/// The longest one read or write on a server's connection may wait.
const STALLED: Duration = Duration::from_secs(30);

/// The largest answer read from one server. A profile download is the largest answer a server
/// gives, and it is at most [`super::api::PROFILE_MAX`].
const ANSWER_MAX: u64 = super::api::PROFILE_MAX + (1 << 20);

/// The routes a group answers, with the lists each one merges.
const GROUP_LISTS: [(&str, &[&str]); 2] = [
    ("/api/requests", &["requests"]),
    ("/api/captures", &["armed", "ended"]),
];

/// The query keys that reach one server of a group under their own name: `before.<name>` is
/// sent to `<name>` as `before`.
const CURSORS: [&str; 2] = ["before", "since"];

/// Where an entry was written, which an error that asks for a change names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// A project's `[[debug.server]]` entry: its file, and its line where the file shows it.
    Project {
        file: Option<PathBuf>,
        line: Option<usize>,
    },
    /// The developer's own list, in the viewer's settings.
    Own,
}

impl Place {
    /// The place as an error sentence names it.
    fn named(&self) -> String {
        match self {
            Self::Project {
                file: Some(file),
                line: Some(line),
            } => format!("line {line} of `{}`", file.display()),
            Self::Project {
                file: Some(file),
                line: None,
            } => format!("`[[debug.server]]` in `{}`", file.display()),
            Self::Project { file: None, .. } => "`[[debug.server]]` in `nvs.toml`".to_owned(),
            Self::Own => "your own server list in the viewer's settings".to_owned(),
        }
    }
}

/// One server the developer reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) group: Option<String>,
    /// The fingerprint as written, `sha256:<base64>`.
    pub(crate) fingerprint: Option<String>,
    pub(crate) place: Place,
}

/// The developer's key and the certificate the client presents around it.
struct Identity {
    cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
    /// The public key as `nvs debug key` prints it.
    public: String,
}

/// The servers this service reaches, and the developer's key once it is read.
pub(crate) struct Servers {
    project: Vec<Entry>,
    /// The developer's own Novis folder, where `nvs debug key` keeps the key.
    developer: Option<PathBuf>,
    identity: Mutex<Option<Arc<Identity>>>,
}

/// An answer passed back to the viewer.
pub(crate) struct Answer {
    pub(crate) status: StatusCode,
    pub(crate) content_type: Option<HeaderValue>,
    pub(crate) disposition: Option<HeaderValue>,
    pub(crate) body: Vec<u8>,
}

impl Answer {
    /// A JSON answer from the local service.
    fn json(status: StatusCode, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: Some(HeaderValue::from_static("application/json")),
            disposition: None,
            body,
        }
    }

    /// A JSON error from the local service.
    fn error(status: StatusCode, message: &str) -> Self {
        let (status, body) = error(status, message);
        Self::json(status, body)
    }
}

/// What a request names: one server, a group, or neither.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Aim {
    Local,
    Server(String),
    Group(String),
}

impl Aim {
    /// The aim of a request with `query`: the value of `server` or of `group`. A query that names
    /// both is an error.
    pub(crate) fn of(query: Option<&str>) -> Result<Self, String> {
        let mut aim = Self::Local;
        for (key, value) in pairs(query) {
            let next = match key {
                "remote" => Self::Server(decoded(value)),
                "group" => Self::Group(decoded(value)),
                _ => continue,
            };
            if aim != Self::Local {
                return Err("Name one `remote` server or one `group`, not both.".to_owned());
            }
            aim = next;
        }
        Ok(aim)
    }
}

impl Servers {
    /// The project's entries in `snapshot`, with the file and line each was written on, and the
    /// developer's folder.
    pub(crate) fn new(snapshot: &nvs_config::Snapshot) -> Self {
        let written = snapshot
            .config
            .debug
            .as_ref()
            .map(|debug| debug.server.as_slice())
            .unwrap_or_default();
        let project = written
            .iter()
            .enumerate()
            .filter_map(|(index, server)| {
                let file = [
                    format!("debug.server.{index}.fingerprint"),
                    format!("debug.server.{index}.name"),
                    format!("debug.server.{index}"),
                    "debug.server".to_owned(),
                ]
                .iter()
                .find_map(|key| snapshot.origins.get(key))
                .map(|origin| origin.path.clone());
                let line = file.as_deref().and_then(|file| {
                    let text = std::fs::read_to_string(file).ok()?;
                    entry_line(&text, index, server.fingerprint.is_some())
                });
                Some(Entry {
                    name: server.name.clone()?,
                    address: server.address.clone()?,
                    group: server.group.clone(),
                    fingerprint: server.fingerprint.clone(),
                    place: Place::Project { file, line },
                })
            })
            .collect();
        Self {
            project,
            developer: nvs_config::data::developer(),
            identity: Mutex::new(None),
        }
    }

    /// Every server: the project's, then the developer's own whose name the project does not
    /// use. The second list is the developer's entries the project's hide, and the third why the
    /// developer's list cannot be read, if it cannot.
    fn all(&self, settings: &Store) -> (Vec<Entry>, Vec<Own>, Option<String>) {
        let mut entries = self.project.clone();
        let mut hidden = Vec::new();
        let (own, problem) = match settings.servers() {
            Ok(own) => (own, None),
            Err(problem) => (Vec::new(), Some(problem)),
        };
        for server in own {
            if entries.iter().any(|entry| entry.name == server.name) {
                hidden.push(server);
                continue;
            }
            entries.push(Entry {
                name: server.name,
                address: server.address,
                group: server.group,
                fingerprint: server.fingerprint,
                place: Place::Own,
            });
        }
        (entries, hidden, problem)
    }

    /// `GET /api/servers`: every server, where it was written, and the developer's public key,
    /// which is `null` before `nvs debug key` ran.
    pub(crate) fn list(&self, settings: &Store) -> (StatusCode, Vec<u8>) {
        let (entries, hidden, problem) = self.all(settings);
        let servers: Vec<Value> = entries
            .iter()
            .map(|entry| {
                let (from, file, line) = match &entry.place {
                    Place::Project { file, line } => (
                        "project",
                        file.as_ref().map(|file| file.display().to_string()),
                        *line,
                    ),
                    Place::Own => ("own", None, None),
                };
                serde_json::json!({
                    "name": entry.name,
                    "address": entry.address,
                    "group": entry.group,
                    "fingerprint": entry.fingerprint,
                    "from": from,
                    "file": file,
                    "line": line,
                })
            })
            .collect();
        let hidden: Vec<&str> = hidden.iter().map(|own| own.name.as_str()).collect();
        let key = self.identity().ok().map(|identity| identity.public.clone());
        let body = serde_json::json!({
            "servers": servers,
            "hidden": hidden,
            "key": key,
            "problem": problem,
        });
        (StatusCode::OK, body.to_string().into_bytes())
    }

    /// The request `method` `path` with `query` and `body`, sent where `aim` names.
    pub(crate) fn send(
        &self,
        settings: &Store,
        aim: &Aim,
        method: &Method,
        path: &str,
        query: Option<&str>,
        body: &[u8],
    ) -> Answer {
        if path == "/api/events" {
            return Answer::error(
                StatusCode::BAD_REQUEST,
                "A remote server's event stream is not sent. Read its list again with `since=`.",
            );
        }
        if matches!(path, "/api/servers" | "/api/settings") {
            return Answer::error(
                StatusCode::BAD_REQUEST,
                "This route is answered by your own `nvs debug` only. Remove `remote` and \
                 `group` from the query.",
            );
        }
        let (entries, _, problem) = self.all(settings);
        match aim {
            Aim::Local => Answer::error(StatusCode::BAD_REQUEST, "No server is named."),
            Aim::Server(name) => {
                let Some(entry) = entries.iter().find(|entry| &entry.name == name) else {
                    return Answer::error(StatusCode::NOT_FOUND, &unknown("server", name, problem));
                };
                let query = query_for(query, None);
                match self.exchange(entry, method, path, query.as_deref(), body) {
                    Ok(answer) => answer,
                    Err(why) => {
                        let body = serde_json::json!({ "error": why, "server": entry.name });
                        Answer::json(StatusCode::BAD_GATEWAY, body.to_string().into_bytes())
                    }
                }
            }
            Aim::Group(group) => {
                let members: Vec<&Entry> = entries
                    .iter()
                    .filter(|entry| entry.group.as_ref() == Some(group))
                    .collect();
                if members.is_empty() {
                    return Answer::error(StatusCode::NOT_FOUND, &unknown("group", group, problem));
                }
                self.group(&members, method, path, query, body)
            }
        }
    }

    /// The request sent to every server of `members`, merged.
    fn group(
        &self,
        members: &[&Entry],
        method: &Method,
        path: &str,
        query: Option<&str>,
        body: &[u8],
    ) -> Answer {
        let merges = |wanted: &Method| *method == *wanted;
        let lists = GROUP_LISTS
            .iter()
            .find(|(route, _)| *route == path)
            .map(|(_, lists)| *lists);
        let arms = path == "/api/captures" && merges(&Method::POST);
        let lists = match lists {
            Some(lists) if merges(&Method::GET) || merges(&Method::HEAD) => lists,
            Some(_) if arms => &[][..],
            _ => {
                return Answer::error(
                    StatusCode::BAD_REQUEST,
                    "A group answers `GET /api/requests`, `GET /api/captures` and \
                     `POST /api/captures`. Name one server with `remote=` for this route.",
                );
            }
        };
        let answers: Vec<(&Entry, Result<Answer, String>)> = std::thread::scope(|scope| {
            let running: Vec<_> = members
                .iter()
                .map(|entry| {
                    let query = query_for(query, Some(&entry.name));
                    scope.spawn(move || self.exchange(entry, method, path, query.as_deref(), body))
                })
                .collect();
            members
                .iter()
                .copied()
                .zip(running)
                .map(|(entry, thread)| {
                    let answer = thread
                        .join()
                        .unwrap_or_else(|_| Err("the request to it failed".to_owned()));
                    (entry, answer)
                })
                .collect()
        });
        let body = merge(answers, lists);
        Answer::json(StatusCode::OK, body.to_string().into_bytes())
    }

    /// The developer's identity, read once from their folder. Not cached while it is missing, so
    /// a key made after the service started is used at once.
    fn identity(&self) -> Result<Arc<Identity>, String> {
        let mut held = self.identity.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(identity) = held.as_ref() {
            return Ok(Arc::clone(identity));
        }
        let folder = self.developer.as_deref().ok_or_else(|| {
            "your configuration folder is not known. Set `APPDATA` on Windows, or `HOME` on \
             macOS and Linux."
                .to_owned()
        })?;
        let identity = Arc::new(read_identity(folder)?);
        *held = Some(Arc::clone(&identity));
        Ok(identity)
    }

    /// One request to `entry`, and its answer. The error says why there is none.
    fn exchange(
        &self,
        entry: &Entry,
        method: &Method,
        path: &str,
        query: Option<&str>,
        body: &[u8],
    ) -> Result<Answer, String> {
        let identity = self.identity()?;
        let (host, _) = host_and_port(&entry.address)
            .ok_or_else(|| format!("the address `{}` has no port", entry.address))?;
        let pin = match entry.fingerprint.as_deref() {
            Some(spelled) => Some(nvs_config::debug_remote::fingerprint(spelled).map_err(
                |why| {
                    format!(
                        "the fingerprint of `{}` is not valid: {why}. Correct it at {}.",
                        entry.name,
                        entry.place.named()
                    )
                },
            )?),
            None => None,
        };
        let seen = Arc::new(Mutex::new(None));
        let config = client_config(&identity, pin, &seen)?;
        let name = ServerName::try_from(host.to_owned())
            .map_err(|_| format!("`{host}` is not a host name"))?;
        let mut conn = rustls::ClientConnection::new(Arc::new(config), name)
            .map_err(|err| format!("cannot start TLS: {err}"))?;
        let mut stream = connect(&entry.address)
            .map_err(|err| format!("cannot connect to `{}`: {err}", entry.address))?;
        while conn.is_handshaking() {
            if let Err(err) = conn.complete_io(&mut stream) {
                return Err(handshake_failed(entry, pin, &seen, &identity, &err));
            }
        }
        let mut tls = rustls::StreamOwned::new(conn, stream);
        let mut head = format!(
            "{method} {path}{}{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            if query.is_some() { "?" } else { "" },
            query.unwrap_or(""),
            entry.address
        );
        if !body.is_empty() || matches!(*method, Method::POST | Method::PUT) {
            head.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        head.push_str("\r\n");
        tls.write_all(head.as_bytes())
            .and_then(|()| tls.write_all(body))
            .and_then(|()| tls.flush())
            .map_err(|err| format!("the request was not sent: {err}"))?;
        let mut bytes = Vec::new();
        let read = (&mut tls).take(ANSWER_MAX + 1).read_to_end(&mut bytes);
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > ANSWER_MAX {
            return Err(format!("the answer is larger than {ANSWER_MAX} bytes"));
        }
        if let Err(err) = read
            && err.kind() != io::ErrorKind::UnexpectedEof
        {
            return Err(format!("the answer was not read: {err}"));
        }
        parse_answer(&bytes)
    }
}

/// The error for a `kind` (`server` or `group`) named `name` that no entry has.
fn unknown(kind: &str, name: &str, problem: Option<String>) -> String {
    let mut message = format!(
        "No {kind} is named `{name}`. `GET /api/servers` lists the servers of the project and \
         your own."
    );
    if let Some(problem) = problem {
        message.push_str(&format!(" Your own list cannot be read: {problem}"));
    }
    message
}

/// The developer's key in `folder`, and a self-signed certificate around it with an empty
/// subject.
fn read_identity(folder: &Path) -> Result<Identity, String> {
    let path = folder.join(nvs_config::data::DEVELOPER_KEY);
    let pem = match std::fs::read_to_string(&path) {
        Ok(pem) => pem,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(
                "you have no debug key. Run `nvs debug key`, and add the line it prints \
                        to `[debug.remote] keys` in the project's `nvs.toml`."
                    .to_owned(),
            );
        }
        Err(err) => return Err(format!("cannot read your key `{}`: {err}", path.display())),
    };
    let pair = super::secure::read_developer_key(&pem, &path)?;
    let public = <[u8; 32]>::try_from(pair.public_key_raw())
        .map(|raw| nvs_config::debug_remote::spell_key(&raw))
        .map_err(|_| format!("`{}` is not an Ed25519 key", path.display()))?;
    let failed = |err: rcgen::Error| format!("cannot make your client certificate: {err}");
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).map_err(failed)?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    let cert = params.self_signed(&pair).map_err(failed)?;
    Ok(Identity {
        cert: cert.der().clone(),
        key: PrivatePkcs8KeyDer::from(pair.serialize_der()),
        public,
    })
}

/// A TLS 1.3 client configuration that presents `identity` and checks the server against `pin`,
/// or against the web's certificate authorities without one. `seen` gets the fingerprint the
/// server presented. It offers the ALPN protocol [`nvs_config::debug_remote::ALPN`], so a proxy
/// on a server's port 443 routes the connection to the debug service, and the server ignores it.
fn client_config(
    identity: &Identity,
    pin: Option<[u8; 32]>,
    seen: &Arc<Mutex<Option<[u8; 32]>>>,
) -> Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|err| format!("cannot use TLS 1.3: {err}"))?;
    let builder = match pin {
        Some(pin) => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                pin,
                seen: Arc::clone(seen),
                algorithms: provider.signature_verification_algorithms,
            })),
        None => builder.with_root_certificates(rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        }),
    };
    let mut config = builder
        .with_client_auth_cert(
            vec![identity.cert.clone()],
            PrivateKeyDer::from(identity.key.clone_key()),
        )
        .map_err(|err| format!("cannot use your key: {err}"))?;
    config.alpn_protocols = vec![nvs_config::debug_remote::ALPN.to_vec()];
    Ok(config)
}

/// Why the handshake with `entry` failed, and what changes it.
fn handshake_failed(
    entry: &Entry,
    pin: Option<[u8; 32]>,
    seen: &Mutex<Option<[u8; 32]>>,
    identity: &Identity,
    err: &io::Error,
) -> String {
    let seen = *seen.lock().unwrap_or_else(PoisonError::into_inner);
    if let (Some(pin), Some(seen)) = (pin, seen)
        && pin != seen
    {
        return format!(
            "the server `{}` presented the certificate fingerprint `{}`, and {} pins `{}`. \
             Nothing was sent to it. If the server's certificate changed on purpose, run \
             `nvs debug fingerprint` on the server and change that line.",
            entry.name,
            nvs_config::debug_remote::spell_fingerprint(&seen),
            entry.place.named(),
            nvs_config::debug_remote::spell_fingerprint(&pin),
        );
    }
    let tls = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::AlertReceived(
            rustls::AlertDescription::HandshakeFailure
            | rustls::AlertDescription::CertificateRequired,
        )) => format!(
            "the server `{}` did not accept your key. Its `[debug.remote] keys` must list \
             `{}`.",
            entry.name, identity.public
        ),
        Some(rustls::Error::InvalidCertificate(why)) => format!(
            "the certificate of the server `{}` is not valid for `{}`: {why:?}. Add the \
             `fingerprint` line that `nvs debug fingerprint` prints on the server at {}.",
            entry.name,
            entry.address,
            entry.place.named()
        ),
        _ => format!("the TLS connection to `{}` failed: {err}", entry.name),
    }
}

/// A server certificate verifier that passes the certificate whose public key has the SHA-256
/// `pin`, and reads nothing else in it.
#[derive(Debug)]
struct Pinned {
    pin: [u8; 32],
    seen: Arc<Mutex<Option<[u8; 32]>>>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let seen = super::secure::spki_sha256(end_entity).map_err(rustls::Error::General)?;
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(seen);
        if seen == self.pin {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("another fingerprint".to_owned()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// A connection to `address`, trying each address its name resolves to.
fn connect(address: &str) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "the name has no address");
    for addr in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT) {
            Ok(stream) => {
                stream.set_read_timeout(Some(STALLED))?;
                stream.set_write_timeout(Some(STALLED))?;
                return Ok(stream);
            }
            Err(err) => last = err,
        }
    }
    Err(last)
}

/// The host and port of `address`, the host without the brackets of an IPv6 address.
fn host_and_port(address: &str) -> Option<(&str, u16)> {
    let (host, port) = address.rsplit_once(':')?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    Some((host, port.parse().ok()?))
}

/// The answer in `bytes`: its status, the two headers passed on, and its body, put together from
/// its chunks where it was sent in chunks.
fn parse_answer(bytes: &[u8]) -> Result<Answer, String> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut response = httparse::Response::new(&mut headers);
    let start = match response.parse(bytes) {
        Ok(httparse::Status::Complete(start)) => start,
        Ok(httparse::Status::Partial) => return Err("the answer ended early".to_owned()),
        Err(err) => return Err(format!("the answer is not HTTP: {err}")),
    };
    let status = response
        .code
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or("the answer has no status")?;
    let header = |name: &str| {
        response
            .headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value)
    };
    let chunked = header("transfer-encoding").is_some_and(|value| {
        String::from_utf8_lossy(value)
            .to_ascii_lowercase()
            .contains("chunked")
    });
    let length = header("content-length")
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|value| value.trim().parse::<usize>().ok());
    let rest = &bytes[start..];
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(length) = length {
        rest.get(..length).ok_or("the answer ended early")?.to_vec()
    } else {
        rest.to_vec()
    };
    let value = |name: &str| header(name).and_then(|value| HeaderValue::from_bytes(value).ok());
    Ok(Answer {
        status,
        content_type: value("content-type"),
        disposition: value("content-disposition"),
        body,
    })
}

/// The body of a chunked answer.
fn dechunk(mut rest: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let end = rest
            .windows(2)
            .position(|pair| pair == b"\r\n")
            .ok_or("the answer ended inside a chunk")?;
        let size = std::str::from_utf8(&rest[..end])
            .ok()
            .and_then(|line| usize::from_str_radix(line.split(';').next()?.trim(), 16).ok())
            .ok_or("a chunk has no size")?;
        rest = &rest[end + 2..];
        if size == 0 {
            return Ok(body);
        }
        let chunk = rest.get(..size).ok_or("the answer ended inside a chunk")?;
        body.extend_from_slice(chunk);
        rest = rest
            .get(size + 2..)
            .ok_or("the answer ended inside a chunk")?;
    }
}

/// The page each server of a group gave, merged: each list in `lists` with `server` on every row,
/// newest first, and `servers` with each server's other keys, or `missing` and why.
fn merge(answers: Vec<(&Entry, Result<Answer, String>)>, lists: &[&str]) -> Value {
    let mut merged: Vec<Vec<Value>> = vec![Vec::new(); lists.len()];
    let mut servers = Map::new();
    for (entry, answer) in answers {
        let page = answer.and_then(|answer| {
            let page: Value = serde_json::from_slice(&answer.body)
                .map_err(|_| format!("it answered {} without JSON", answer.status))?;
            if answer.status.is_success() {
                Ok(page)
            } else {
                Err(page["error"]
                    .as_str()
                    .map_or_else(|| format!("it answered {}", answer.status), str::to_owned))
            }
        });
        let mut page = match page {
            Ok(Value::Object(page)) => page,
            Ok(_) => {
                servers.insert(
                    entry.name.clone(),
                    serde_json::json!({ "missing": "it answered something that is not an object" }),
                );
                continue;
            }
            Err(why) => {
                servers.insert(entry.name.clone(), serde_json::json!({ "missing": why }));
                continue;
            }
        };
        for (list, into) in lists.iter().zip(&mut merged) {
            if let Some(Value::Array(rows)) = page.remove(*list) {
                into.extend(rows.into_iter().map(|mut row| {
                    if let Value::Object(fields) = &mut row {
                        fields.insert("server".to_owned(), Value::String(entry.name.clone()));
                    }
                    row
                }));
            }
        }
        servers.insert(entry.name.clone(), Value::Object(page));
    }
    let mut body = Map::new();
    for (list, mut rows) in lists.iter().zip(merged) {
        rows.sort_by_key(|row| std::cmp::Reverse(time_of(row)));
        body.insert((*list).to_owned(), Value::Array(rows));
    }
    body.insert("servers".to_owned(), Value::Object(servers));
    Value::Object(body)
}

/// The time a merged row is ordered by: a request's `start_us`, or a capture's `until_ms` or
/// `ended_ms`.
fn time_of(row: &Value) -> i64 {
    ["start_us", "until_ms", "ended_ms"]
        .iter()
        .find_map(|key| row[*key].as_i64())
        .unwrap_or(i64::MIN)
}

/// The query sent to a server: `query` without `server` and `group`. For a group's server `name`,
/// `before.<name>` and `since.<name>` become `before` and `since`, and every other server's are
/// left out.
fn query_for(query: Option<&str>, name: Option<&str>) -> Option<String> {
    let kept: Vec<String> = pairs(query)
        .filter_map(|(key, value)| {
            if matches!(key, "remote" | "group") {
                return None;
            }
            for cursor in CURSORS {
                if let Some(server) = key
                    .strip_prefix(cursor)
                    .and_then(|rest| rest.strip_prefix('.'))
                {
                    return (Some(decoded(server).as_str()) == name)
                        .then(|| format!("{cursor}={value}"));
                }
            }
            Some(if value.is_empty() && !key.is_empty() {
                key.to_owned()
            } else {
                format!("{key}={value}")
            })
        })
        .collect();
    (!kept.is_empty()).then(|| kept.join("&"))
}

/// The `key=value` pairs of `query`, as written.
fn pairs(query: Option<&str>) -> impl Iterator<Item = (&str, &str)> {
    query
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
}

/// `value` with its `%XX` escapes and `+` decoded. A malformed escape is kept as written.
fn decoded(value: &str) -> String {
    let hex = |byte: u8| char::from(byte).to_digit(16);
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = match bytes.get(at..at + 3) {
            Some([b'%', high, low]) => hex(*high).zip(hex(*low)),
            _ => None,
        };
        match (escaped, bytes[at]) {
            (Some((high, low)), _) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
                at += 3;
                continue;
            }
            (None, b'+') => out.push(b' '),
            (None, byte) => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The line, from 1, of the `index`th `[[debug.server]]` entry in `text`: its `fingerprint` line
/// where `pinned`, and otherwise its header. `None` where the file does not write the list as
/// `[[debug.server]]` tables.
fn entry_line(text: &str, index: usize, pinned: bool) -> Option<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let header = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == "[[debug.server]]")
        .nth(index)
        .map(|(at, _)| at)?;
    if pinned {
        let found = lines[header + 1..]
            .iter()
            .take_while(|line| !line.trim_start().starts_with('['))
            .position(|line| {
                line.trim_start()
                    .strip_prefix("fingerprint")
                    .is_some_and(|rest| rest.trim_start().starts_with('='))
            });
        if let Some(found) = found {
            return Some(header + 2 + found);
        }
    }
    Some(header + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_debug_client_names_a_server_or_a_group_and_sends_each_server_its_own_cursor() {
        assert_eq!(Aim::of(Some("limit=5")), Ok(Aim::Local));
        assert_eq!(
            Aim::of(Some("remote=eu%201&limit=5")),
            Ok(Aim::Server("eu 1".to_owned()))
        );
        assert_eq!(
            Aim::of(Some("group=shop")),
            Ok(Aim::Group("shop".to_owned()))
        );
        assert!(Aim::of(Some("remote=a&group=b")).is_err());
        assert_eq!(
            query_for(Some("remote=a&limit=5&status=5xx"), None).as_deref(),
            Some("limit=5&status=5xx")
        );
        assert_eq!(query_for(Some("remote=a"), None), None);
        assert_eq!(
            query_for(
                Some("group=g&before.one=40&before.two=7&limit=5"),
                Some("two")
            )
            .as_deref(),
            Some("before=7&limit=5")
        );
        assert_eq!(query_for(Some("group=g&since.one=3"), Some("two")), None);
    }

    #[test]
    fn remote_debug_client_finds_the_line_an_entry_pins_its_fingerprint_on() {
        let text = "[debug]\nlisten = \"127.0.0.1:8137\"\n\n[[debug.server]]\nname = \"one\"\n\
                    address = \"a:1\"\n\n[[debug.server]]\nname = \"two\"\naddress = \"b:1\"\n\
                    fingerprint = \"sha256:x\"\n";
        assert_eq!(entry_line(text, 0, false), Some(4));
        assert_eq!(entry_line(text, 1, true), Some(11));
        assert_eq!(entry_line(text, 0, true), Some(4));
        assert_eq!(entry_line(text, 2, false), None);
    }

    #[test]
    fn remote_debug_client_merges_a_groups_pages_newest_first_and_names_a_missing_server() {
        let entry = |name: &str| Entry {
            name: name.to_owned(),
            address: "a:1".to_owned(),
            group: Some("shop".to_owned()),
            fingerprint: None,
            place: Place::Own,
        };
        let (one, two, gone) = (entry("one"), entry("two"), entry("gone"));
        let page = |rows: Value| {
            Ok(Answer::json(
                StatusCode::OK,
                serde_json::json!({ "watermark": 3, "requests": rows, "older": null })
                    .to_string()
                    .into_bytes(),
            ))
        };
        let merged = merge(
            vec![
                (
                    &one,
                    page(
                        serde_json::json!([{ "id": 2, "start_us": 30 }, { "id": 1, "start_us": 10 }]),
                    ),
                ),
                (&two, page(serde_json::json!([{ "id": 9, "start_us": 20 }]))),
                (&gone, Err("cannot connect".to_owned())),
            ],
            &["requests"],
        );
        let order: Vec<(i64, &str)> = merged["requests"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|row| {
                (
                    row["start_us"].as_i64().expect("a time"),
                    row["server"].as_str().expect("a server"),
                )
            })
            .collect();
        assert_eq!(order, [(30, "one"), (20, "two"), (10, "one")]);
        assert_eq!(merged["servers"]["two"]["watermark"], 3);
        assert_eq!(merged["servers"]["gone"]["missing"], "cannot connect");
    }

    #[test]
    fn remote_debug_client_reads_a_chunked_answer() {
        let answer = parse_answer(
            b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\n\r\n\
              3\r\n{\"a\r\n4\r\n\":1}\r\n0\r\n\r\n",
        )
        .expect("an answer");
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.body, b"{\"a\":1}");
        assert!(parse_answer(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nshort").is_err());
    }
}
