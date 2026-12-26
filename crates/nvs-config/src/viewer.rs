//! The debug viewer's link, its token, whether a service runs and where each running one is listed:
//! what `nvs debug`, `nvs debug link`, `nvs debug list` and `nvs debug open` each read
//! (`rule:testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path`,
//! `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`).
//!
//! It is here because this crate owns the data folder ([`crate::data::Folder`]), so the token rule
//! has one copy and the link an editor shows is the one the next service admits.
//!
//! **`[debug] url`** is the address a browser opens when a published port or a proxy puts the
//! viewer somewhere other than the bound address. [`PublicUrl`] reads it, [`validate`] refuses a
//! value it cannot read where it is written, and [`links_at`] prints the links at its origin.
//!
//! **The token** is the file `[debug] token_file` names when it exists, or else one per person:
//! `debug-viewer.token` in the developer's folder ([`crate::data::developer`]), so one sign-in of a
//! browser covers every local service of that person. Only where the environment names no
//! developer folder, such as for a service account, it is the data folder's `debug/viewer.token`.
//! [`token`] is the one place that chooses ([`own_token_file`]), and it creates the file the first
//! time as 32 bytes from the thread's CSPRNG, written as hex. A caller that warns about a named
//! file that does not exist checks it before it calls [`token`], because this crate prints
//! nothing. On loopback the cookie that carries it is named by its hash ([`loopback_cookie`]).
//!
//! **Whether a service runs** is whether `debug/service.lock` is held. [`probe`] takes the lock and
//! lets go of it at once, so a service that starts in that instant tries its lock again.
//!
//! **Each running service has one [`Entry`]** under [`services`], the user's cache folder and
//! `debug/services/` in it, one file per data folder named by the BLAKE3 hash of its canonical path,
//! so a restarted service replaces its own. The folder is per user and private, so every binary of
//! the account lists the same services. An entry has the data folder, the bound address, the
//! project folder, the token file, the process id, the version and the start time, written as
//! TOML. **It never has the token**: a reader reads the token from the file the entry names, after
//! the data folder passes the ownership check. A service writes its entry once it holds the lock
//! and its socket is bound, under a temporary name it then renames, and deletes it when it exits
//! cleanly.
//!
//! **An entry is live only while its lock is held, never by its process id**, which another
//! process can reuse. [`live`] keeps an entry whose data folder's lock is held, and deletes one
//! whose lock is free while it holds that lock itself, so a service that restarts in that instant
//! cannot lose the entry it writes next. A killed service leaves its entry, and the next reader
//! deletes it.
//!
//! **What it spends:** one read of the token file, its creation the first time, and one lock probe.
//! A running service spends one file of a few hundred bytes, and a reader one directory read and
//! one lock probe per entry. Nothing is held in memory.

use std::fs::{OpenOptions, TryLockError};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use rand::RngExt;
use serde::{Deserialize, Serialize};

/// The path prefix an editor frames the viewer under. The token is the segment after it.
pub const EMBED: &str = "/embed/";

/// The link `nvs debug` prints for `addr` and `token`, and the link an editor frames. Off loopback
/// the scheme is `https`, and an unspecified address is named `localhost`.
#[must_use]
pub fn links(addr: SocketAddr, token: &str) -> (String, String) {
    links_at(&origin(addr), token)
}

/// [`links`] at `origin`, a scheme, a host and a port with no path: [`origin`] of the bound
/// address, or [`PublicUrl::origin`] where `[debug] url` is set.
#[must_use]
pub fn links_at(origin: &str, token: &str) -> (String, String) {
    (
        format!("{origin}/?token={token}"),
        format!("{origin}{EMBED}{token}/"),
    )
}

/// `[debug] url`, read: the scheme, the host and the port a browser opens the viewer at, when a
/// published port or a proxy puts it somewhere other than the bound address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicUrl {
    /// `https` rather than `http`.
    pub tls: bool,
    /// The host, in lower case, an IPv6 address without its brackets.
    pub host: String,
    /// The port, the scheme's own where none is written.
    pub port: u16,
}

impl PublicUrl {
    /// `text` as one absolute `http` or `https` URL with no user, path, query or fragment. A
    /// single `/` after the host is allowed.
    ///
    /// # Errors
    ///
    /// What is wrong, as a clause completing "`[debug] url` is `…`, and".
    pub fn parse(text: &str) -> Result<Self, String> {
        let lower = text.to_ascii_lowercase();
        let (tls, rest) = if let Some(rest) = lower.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = lower.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err("it must start with `http://` or `https://`".to_owned());
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.contains(['/', '?', '#', '@']) {
            return Err("it must have no path, query, fragment or user name".to_owned());
        }
        let (host, port) = if let Some(bracketed) = rest.strip_prefix('[') {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or_else(|| "its IPv6 address has no `]`".to_owned())?;
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err(format!("`{host}` is not an IPv6 address"));
            }
            match after {
                "" => (host, None),
                _ => (
                    host,
                    Some(
                        after
                            .strip_prefix(':')
                            .ok_or_else(|| "a `:` must follow the `]`".to_owned())?,
                    ),
                ),
            }
        } else {
            match rest.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (rest, None),
            }
        };
        let named = rest.starts_with('[')
            || (!host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')));
        if !named {
            return Err("it must name a host".to_owned());
        }
        let port = match port {
            None => {
                if tls {
                    443
                } else {
                    80
                }
            }
            Some(port) => port
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(|| format!("`{port}` is not a port"))?,
        };
        Ok(Self {
            tls,
            host: host.to_owned(),
            port,
        })
    }

    /// The URL as a browser sends it in `Origin`: the scheme, the host and the port, the port left
    /// out where it is the scheme's own.
    #[must_use]
    pub fn origin(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == if self.tls { 443 } else { 80 } {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{}", self.port)
        }
    }

    /// Whether a `Host` header of `name`, without brackets, and `port`, absent where none is
    /// written, names this URL.
    #[must_use]
    pub fn names(&self, name: &str, port: Option<u16>) -> bool {
        let port = port.unwrap_or(if self.tls { 443 } else { 80 });
        port == self.port && name.eq_ignore_ascii_case(&self.host)
    }
}

/// The merged tree's `[debug] url`.
///
/// # Errors
///
/// `E0601`, the code a directive with an invalid value gets, when the value is not a URL
/// [`PublicUrl::parse`] reads.
pub fn validate(
    config: &crate::tree::Config,
    origins: &std::collections::BTreeMap<String, crate::resolve::Origin>,
) -> Result<(), nvs_diagnostics::Diagnostic> {
    let Some(url) = config.debug.as_ref().and_then(|debug| debug.url.as_deref()) else {
        return Ok(());
    };
    PublicUrl::parse(url).map(drop).map_err(|why| {
        nvs_diagnostics::Diagnostic::error(
            nvs_diagnostics::code::E_BAD_DIRECTIVE,
            format!("`[debug] url` is `{url}`, and {why}"),
        )
        .with_note(format!(
            "the value is the address a browser opens the debug viewer at{}",
            crate::resolve::origin_note(origins.get("debug.url"))
        ))
        .with_help("write a URL such as `\"https://debug.example.com\"`".to_owned())
    })
}

/// The scheme, host and port the viewer on `addr` is reached at, with no path: `http` on loopback,
/// `https` off it, and `localhost` for an unspecified address. [`links`] and the inline debug
/// block's link to a request (`rule:errors/debug-dump`) both start with it.
#[must_use]
pub fn origin(addr: SocketAddr) -> String {
    if addr.ip().is_loopback() {
        format!("http://{addr}")
    } else if addr.ip().is_unspecified() {
        format!("https://localhost:{}", addr.port())
    } else {
        format!("https://{addr}")
    }
}

/// The address `[debug] listen` names in `listen`, when it is an IP address and a port other than
/// `0`: the one a link to the viewer can name.
#[must_use]
pub fn linkable(listen: &str) -> Option<SocketAddr> {
    listen
        .parse::<SocketAddr>()
        .ok()
        .filter(|addr| addr.port() != 0)
}

/// The file the token is read from when `[debug] token_file` names none: `debug-viewer.token` in
/// the developer's folder ([`crate::data::developer`]), so every local service of one person admits
/// one token, or `own`, the data folder's `debug/viewer.token`, where the environment names no
/// developer folder, such as for a service account.
#[must_use]
pub fn own_token_file(own: &Path) -> PathBuf {
    crate::data::developer().map_or_else(
        || own.to_owned(),
        |folder| folder.join(crate::data::DEVELOPER_TOKEN),
    )
}

/// The token in `named` when that file exists, or in [`own_token_file`] of `own`, created here
/// the first time, and the file it was read from. The error is the message to print.
///
/// # Errors
///
/// When the file cannot be read or written, or its token is shorter than 16 characters or has a
/// character a link, a cookie or a path segment cannot carry as it is.
pub fn token(named: Option<&Path>, own: &Path) -> Result<(String, PathBuf), String> {
    let path = match named.filter(|path| path.exists()) {
        Some(path) => path.to_owned(),
        None => {
            let path = own_token_file(own);
            if !path.exists() {
                new_token(&path)?;
            }
            path
        }
    };
    read_token(&path).map(|token| (token, path))
}

/// Writes a new token of 32 random bytes, as hex, to `path`, and creates its folder privately
/// when it does not exist. Every browser signed in with the old token is signed out once each
/// service restarts.
///
/// # Errors
///
/// The message to print when the folder or the file cannot be written.
pub fn new_token(path: &Path) -> Result<(), String> {
    if let Some(folder) = path.parent().filter(|folder| !folder.is_dir()) {
        crate::data::create_private_root(folder)
            .map_err(|err| format!("cannot create `{}`: {err}", folder.display()))?;
    }
    write_private(path, random_token().as_bytes())
}

/// 32 random bytes, as hex.
#[must_use]
pub fn random_token() -> String {
    let bytes: [u8; 32] = rand::rng().random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The token in `path`, which exists. Nothing is created.
///
/// # Errors
///
/// When the file cannot be read, or its token is shorter than 16 characters or has a character a
/// link, a cookie or a path segment cannot carry as it is.
pub fn read_token(path: &Path) -> Result<String, String> {
    let token = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read `{}`: {err}", path.display()))?
        .trim()
        .to_owned();
    if token.len() < 16
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
    {
        return Err(
            "the debug viewer's token must be at least 16 characters, each a letter, \
             a digit, `-`, `_`, `.` or `~`"
                .to_owned(),
        );
    }
    Ok(token)
}

/// The name of the cookie that carries `token` on loopback: `nvs-debug-` and the first 16 hex
/// digits of its BLAKE3 hash. A browser sends a loopback cookie to every port, so one sign-in
/// covers every local service of one person, and a service with another token, such as a server
/// reached through a tunnel, sets a cookie of its own name and replaces none.
#[must_use]
pub fn loopback_cookie(token: &str) -> String {
    let hash = blake3::hash(token.as_bytes()).to_hex();
    format!("nvs-debug-{}", &hash[..16])
}

/// Writes `bytes` to `path`, readable by this account alone on Unix. On Windows the file inherits
/// `debug/`'s private access list.
///
/// # Errors
///
/// The message to print when the file cannot be opened or written.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|err| format!("cannot write `{}`: {err}", path.display()))
}

/// Whether a service holds the lock at `path`. The probe takes the lock and lets it go at once.
/// No lock file means no service ever ran there.
///
/// # Errors
///
/// When the lock file exists and cannot be opened or locked.
pub fn probe(path: &Path) -> std::io::Result<bool> {
    let file = match OpenOptions::new().write(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

/// What one running `nvs debug` writes about itself under [`services`]. It never has the token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The data folder, canonical.
    pub data: PathBuf,
    /// The address the viewer's socket is bound to, with the real port when `0` was asked for.
    pub listen: SocketAddr,
    /// `[debug] url`, the address a browser opens, when it is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The service's working directory, the project it runs for.
    pub project: PathBuf,
    /// The file the service read its token from.
    pub token_file: PathBuf,
    /// The service's process id. It is shown, and never used to decide whether the service runs.
    pub pid: u32,
    /// The version of the `nvs` that runs it.
    pub version: String,
    /// When it started, in seconds since the Unix epoch.
    pub started: u64,
}

/// The folder every running service of this user writes its entry into: [`crate::data::user_cache`]
/// and `debug/services` in it. `None` where the environment names no cache folder.
#[must_use]
pub fn services() -> Option<PathBuf> {
    Some(crate::data::user_cache()?.join("debug").join("services"))
}

/// The entry file of the data folder `data`, whose path is canonical, in the folder `services`.
#[must_use]
pub fn entry_path(services: &Path, data: &Path) -> PathBuf {
    let hash = blake3::hash(data.as_os_str().as_encoded_bytes()).to_hex();
    services.join(format!("{hash}.toml"))
}

/// Writes `entry` into `services`, which is created privately, under a temporary name it then
/// renames, so a reader never reads half an entry. Answers the entry's path, which the service
/// deletes when it exits.
///
/// # Errors
///
/// The message to print when the folder cannot be created or the file cannot be written.
pub fn write_entry(services: &Path, entry: &Entry) -> Result<PathBuf, String> {
    crate::data::create_private_root(services)
        .map_err(|err| format!("cannot create `{}`: {err}", services.display()))?;
    let text = toml::to_string(entry).map_err(|err| format!("cannot write the entry: {err}"))?;
    let path = entry_path(services, &entry.data);
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    write_private(&temporary, text.as_bytes())?;
    std::fs::rename(&temporary, &path).map_err(|err| {
        let _ = std::fs::remove_file(&temporary);
        format!("cannot write `{}`: {err}", path.display())
    })?;
    Ok(path)
}

/// Every entry in `services` whose service runs, in the order of their paths. An entry whose lock
/// is free, or that does not read as an entry, is deleted. An entry whose lock cannot be probed is
/// left out and kept.
#[must_use]
pub fn live(services: &Path) -> Vec<Entry> {
    let Ok(dir) = std::fs::read_dir(services) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = dir
        .filter_map(Result::ok)
        .map(|item| item.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    let mut entries = Vec::new();
    for path in paths {
        let Some(entry) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| toml::from_str::<Entry>(&text).ok())
        else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let lock = crate::data::Folder::new(entry.data.clone()).service_lock();
        if let Ok(true) = held_or_cleared(&lock, &path) {
            entries.push(entry);
        }
    }
    entries
}

/// Whether a service holds the lock at `lock`. When none does, this takes the lock, deletes the
/// entry at `entry` while it holds it, and lets it go, so a service that starts meanwhile waits
/// for its lock and writes its entry after the delete.
fn held_or_cleared(lock: &Path, entry: &Path) -> std::io::Result<bool> {
    let file = match OpenOptions::new().write(true).open(lock) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_file(entry);
            return Ok(false);
        }
        Err(err) => return Err(err),
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = std::fs::remove_file(entry);
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loopback_link_is_http_and_the_embed_link_carries_the_token_as_a_segment() {
        let addr: SocketAddr = "127.0.0.1:8137".parse().unwrap();
        let (url, embed) = links(addr, "abcdefghijklmnop");
        assert_eq!(url, "http://127.0.0.1:8137/?token=abcdefghijklmnop");
        assert_eq!(embed, "http://127.0.0.1:8137/embed/abcdefghijklmnop/");
        let any: SocketAddr = "0.0.0.0:9000".parse().unwrap();
        assert_eq!(links(any, "t").1, "https://localhost:9000/embed/t/");
    }

    #[test]
    fn an_entry_whose_lock_is_free_is_deleted_and_a_held_one_is_listed() {
        let root = nvs_repo::scratch_private("viewer-entries");
        let services = root.join("services");
        let entry = |name: &str| Entry {
            data: root.join(name),
            listen: "127.0.0.1:8137".parse().unwrap(),
            url: None,
            project: root.to_path_buf(),
            token_file: root.join(name).join("debug").join("viewer.token"),
            pid: 1,
            version: "0.0.0".to_owned(),
            started: 0,
        };
        let held = entry("held");
        let lock_path = crate::data::Folder::new(held.data.clone()).service_lock();
        std::fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap();
        lock.try_lock().unwrap();
        let held_path = write_entry(&services, &held).unwrap();
        let free_path = write_entry(&services, &entry("free")).unwrap();
        assert_eq!(live(&services), vec![held.clone()]);
        assert!(held_path.exists());
        assert!(!free_path.exists(), "the entry of a free lock is deleted");
        drop(lock);
        assert!(live(&services).is_empty());
        assert!(!held_path.exists());
    }
}
