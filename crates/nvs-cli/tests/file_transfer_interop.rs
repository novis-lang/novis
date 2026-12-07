//! `Core\FileTransfer` against real servers (`rule:core-classes/file-transfer`): one program runs
//! every member of a connection through the built `nvs run`, against OpenSSH's `sshd` over SFTP
//! and against `vsftpd` over explicit FTPS, implicit FTPS and anonymous FTP.
//!
//! **Each server runs unprivileged, in inetd mode.** The test listens on a loopback port of its
//! own and starts one server process per accepted connection, with the socket as its standard
//! input and output (`sshd -i`, and `vsftpd` with `listen=NO`). So no port is guessed, and nothing
//! waits for a server to be ready: the connection is there before the server starts.
//!
//! - `sshd` signs in the user who runs the test, with a key, since only root can check a
//!   password. One case pins the Ed25519 host key and signs in with an Ed25519 key; the other
//!   reads a `known_hosts` file for an RSA host key and signs in with an encrypted ECDSA key.
//! - `vsftpd` runs with `run_as_launching_user`, which cannot check a local user's password
//!   either, so every `vsftpd` case signs in as `anonymous`. The FTPS cases force TLS on the
//!   sign-in and on every data connection, with `require_ssl_reuse`, so a data connection that
//!   does not resume the control connection's TLS session fails. The password sign-in is the
//!   in-process server's case (`crates/nvs-stdlib/src/file_transfer/ftp/tests.rs`).
//!
//! **Where it runs.** It needs Linux, `sshd`, `vsftpd` and `ssh-keygen`. On macOS each case
//! prints why it did not run and passes, unless `NVS_INTEROP` is set, as CI's Linux x86_64 job
//! sets it: there a missing server fails the case. `bun nv linux-test --test file_transfer_interop`
//! runs it in WSL. The file is compiled on Unix alone, since the servers take a socket as their
//! standard input.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};

/// The program every case runs. `list` gives the server's order, so the test sorts its lines.
const PROGRAM: &str = r#"<?nvs
var $partner = Core\FileTransfer::open("partner");
foreach ($partner->list() as Core\FileTransfer\Entry $entry) {
    echo "list ", $entry->name(), " file ", $entry->isFile() ? "yes" : "no", " folder ", $entry->isDirectory() ? "yes" : "no", "\n";
}
$partner->makeDirectory("outbox/2026");
echo "wrote ", $partner->write("outbox/2026/report.csv", "id,total\n1,30\n" as bytes), "\n";
echo "appended ", $partner->append("outbox/2026/report.csv", "2,45\n" as bytes), "\n";
echo $partner->readBytes("outbox/2026/report.csv") as string;
foreach ($partner->readStream("outbox/2026/report.csv", 9) as tainted bytes $chunk) {
    echo "from 9: ", $chunk as string;
}
foreach ($partner->walk("outbox") as Core\FileTransfer\Entry $entry) {
    echo "walk ", $entry->relativePath(), "\n";
}
var $info = $partner->metadata("outbox/2026/report.csv");
echo "size ", $info->size(), " path ", $info->path(), "\n";
try {
    $partner->setModifiedAt("outbox/2026/report.csv", Core\Time\Instant::fromIso("2026-03-01T12:00:00Z"));
    echo "modified ", $partner->metadata("outbox/2026/report.csv")->modifiedAt()?->toEpochSeconds(), "\n";
} catch (IOError $refused) {
    echo "modified refused\n";
}
try {
    $partner->setPermissions("outbox/2026/report.csv", 0o600);
    echo "permissions ", $partner->metadata("outbox/2026/report.csv")->permissions(), "\n";
} catch (IOError $refused) {
    echo "permissions refused\n";
}
echo "big ", $partner->write("big.bin", Core\Bytes::repeat("0123456789abcdef" as bytes, 65536)), "\n";
echo "big back ", Core\Bytes::length($partner->readBytes("big.bin")), "\n";
$partner->write("outbox/2026/sent.csv", "old\n" as bytes);
$partner->move("outbox/2026/report.csv", "outbox/2026/sent.csv");
echo "report ", $partner->exists("outbox/2026/report.csv") ? "yes" : "no", "\n";
echo $partner->readBytes("outbox/2026/sent.csv") as string;
$partner->remove("outbox/2026/sent.csv");
$partner->removeDirectory("outbox/2026");
echo "outbox/2026 ", $partner->exists("outbox/2026") ? "yes" : "no", "\n";
$partner->close();
try {
    $partner->exists("hello.txt");
} catch (LogicError $closed) {
    echo $closed->message, "\n";
}
"#;

/// What [`PROGRAM`] prints after its `list` lines, with the two lines a server may refuse.
fn expected(modified: &str, permissions: &str) -> String {
    format!(
        "wrote 14\nappended 5\nid,total\n1,30\n2,45\nfrom 9: 1,30\n2,45\nwalk 2026\n\
         walk 2026/report.csv\nwalk readme.txt\nsize 19 path outbox/2026/report.csv\n{modified}\n\
         {permissions}\nbig 1048576\nbig back 1048576\nreport no\nid,total\n1,30\n2,45\n\
         outbox/2026 no\nCore\\FileTransfer\\Connection::exists: this connection is closed\n"
    )
}

/// The `list` lines of [`PROGRAM`], sorted.
const LISTED: &str = "list hello.txt file yes folder no\nlist outbox file no folder yes\n";

/// The programs the cases start.
struct Tools {
    sshd: PathBuf,
    vsftpd: PathBuf,
    keygen: PathBuf,
}

/// The first of `names` that is a file, as an absolute path.
fn found(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    folders.extend(["/usr/sbin", "/usr/local/sbin", "/sbin"].map(PathBuf::from));
    names.iter().find_map(|name| {
        folders
            .iter()
            .map(|folder| folder.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// The three programs, or `None` after saying why the case does not run. With `NVS_INTEROP` set,
/// a missing one fails the case.
#[allow(
    clippy::print_stderr,
    reason = "a green line for a case that found no server has to say so"
)]
fn tools() -> Option<Tools> {
    let tools = if cfg!(target_os = "linux") {
        match (found(&["sshd"]), found(&["vsftpd"]), found(&["ssh-keygen"])) {
            (Some(sshd), Some(vsftpd), Some(keygen)) => Some(Tools {
                sshd,
                vsftpd,
                keygen,
            }),
            _ => None,
        }
    } else {
        None
    };
    if tools.is_none() {
        let why = "the interop cases need Linux with `sshd`, `vsftpd` and `ssh-keygen` installed";
        assert!(std::env::var_os("NVS_INTEROP").is_none(), "{why}");
        eprintln!("skipped: {why}");
    }
    tools
}

/// A folder of the case's own, locked to this account so its key files pass the secret check.
fn scratch(case: &str) -> nvs_repo::Scratch {
    nvs_repo::scratch_private(&format!("file-transfer-interop-{case}"))
}

/// The folder a server serves, under `dir`, with the two files [`PROGRAM`] lists.
fn served(dir: &Path) -> PathBuf {
    let root = dir.join("served");
    fs::create_dir_all(root.join("outbox")).expect("the served folder is made");
    fs::write(root.join("hello.txt"), "Hello.\n").expect("a served file is written");
    fs::write(root.join("outbox/readme.txt"), "Files for the partner.\n")
        .expect("a served file is written");
    root
}

/// Runs `program`, with `settings` as `nvs.toml`, in `dir`: what it printed and its exit status.
fn run(dir: &Path, settings: &str) -> (String, bool) {
    fs::write(dir.join("nvs.toml"), settings).expect("the settings file is written");
    fs::write(dir.join("main.nvs"), PROGRAM).expect("the program is written");
    let output = nvs_repo::spawn(env!("CARGO_BIN_EXE_nvs"), &[])
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .arg("run")
        .arg("main.nvs")
        .current_dir(dir)
        .env_remove("NOVIS_NO_INIT")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    (
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        output.status.success(),
    )
}

/// Runs [`PROGRAM`] against `settings` and checks what it printed and what it left on the
/// server: `big.bin` whole, and no part file.
fn check(dir: &Path, root: &Path, settings: &str, modified: &str, permissions: &str, logs: &str) {
    let (out, ok) = run(dir, settings);
    let shown = || format!("{out}\n--- the server's log ---\n{}", read_logs(dir, logs));
    assert!(ok, "the program fails:\n{}", shown());
    let (mut listed, rest): (Vec<&str>, Vec<&str>) =
        out.lines().partition(|line| line.starts_with("list "));
    listed.sort_unstable();
    let listed: String = listed.iter().map(|line| format!("{line}\n")).collect();
    let rest: String = rest.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(listed, LISTED, "{}", shown());
    assert_eq!(rest, expected(modified, permissions), "{}", shown());
    let big = fs::read(root.join("big.bin")).expect("the big file is on the server");
    assert_eq!(
        big,
        b"0123456789abcdef".repeat(65536),
        "the big file reads back whole"
    );
    let names: Vec<String> = fs::read_dir(root)
        .expect("the served folder is read")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().all(|name| !name.ends_with(".part")),
        "a part file is left: {names:?}"
    );
}

/// Every file under `dir` whose name ends with `suffix`, for a failure's message.
fn read_logs(dir: &Path, suffix: &str) -> String {
    let mut text = String::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(suffix) {
                text.push_str(&fs::read_to_string(entry.path()).unwrap_or_default());
            }
        }
    }
    text
}

/// Runs `keygen` with `args`, and fails the case when it fails.
fn keygen(tools: &Tools, args: &[&str]) -> String {
    let output = nvs_repo::spawn(&tools.keygen, &[])
        .args(args)
        .output()
        .expect("`ssh-keygen` runs");
    assert!(
        output.status.success(),
        "ssh-keygen {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A new key of `kind` at `path`, encrypted with `passphrase` when it is not empty.
fn new_key(tools: &Tools, path: &Path, kind: &str, passphrase: &str) {
    let path = path.to_str().expect("the scratch path is UTF-8");
    keygen(
        tools,
        &["-q", "-t", kind, "-N", passphrase, "-C", "", "-f", path],
    );
}

/// The `SHA256:` fingerprint of the public key at `path`.
fn fingerprint(tools: &Tools, path: &Path) -> String {
    let path = path.to_str().expect("the scratch path is UTF-8");
    let line = keygen(tools, &["-l", "-E", "sha256", "-f", path]);
    line.split_whitespace()
        .nth(1)
        .expect("`ssh-keygen -l` prints a fingerprint")
        .to_owned()
}

/// A path as a TOML string.
fn toml(path: &Path) -> String {
    format!("{:?}", path.to_str().expect("the scratch path is UTF-8"))
}

/// The user who runs the test, whom an unprivileged `sshd` signs in.
fn user() -> String {
    let output = nvs_repo::spawn("id", &[])
        .arg("-un")
        .output()
        .expect("`id` runs");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Writes an `sshd` configuration under `dir` that serves `host_key` and lets `client_key.pub`
/// sign in, with SFTP and nothing else, and offers only `ciphers`.
fn sshd_config(dir: &Path, host_key: &Path, client_key: &Path, ciphers: &str) -> PathBuf {
    let authorized = dir.join("authorized_keys");
    fs::copy(client_key.with_extension("pub"), &authorized).expect("the public key is copied");
    let config = dir.join("sshd_config");
    let text = format!(
        "HostKey {}\nAuthorizedKeysFile {}\nPidFile none\nStrictModes no\nUsePAM no\n\
         PasswordAuthentication no\nKbdInteractiveAuthentication no\nAllowTcpForwarding no\n\
         X11Forwarding no\nPermitTTY no\nSubsystem sftp internal-sftp\nLogLevel VERBOSE\n\
         Ciphers {ciphers}\n",
        host_key.display(),
        authorized.display(),
    );
    fs::write(&config, text).expect("the sshd configuration is written");
    config
}

/// Writes a `vsftpd` configuration under `dir` that serves `root` to `anonymous`, with TLS as
/// `tls` says: `None` for plain FTP, `Some(implicit)` for FTPS.
fn vsftpd_config(dir: &Path, root: &Path, tls: Option<bool>) -> PathBuf {
    let empty = dir.join("empty");
    fs::create_dir_all(&empty).expect("the empty folder is made");
    let mut text = format!(
        "listen=NO\nlisten_ipv6=NO\nrun_as_launching_user=YES\nanonymous_enable=YES\n\
         local_enable=NO\nno_anon_password=YES\nanon_root={}\nftp_username={}\nwrite_enable=YES\n\
         anon_upload_enable=YES\nanon_mkdir_write_enable=YES\nanon_other_write_enable=YES\n\
         anon_world_readable_only=NO\nanon_umask=022\nsecure_chroot_dir={}\nseccomp_sandbox=NO\n\
         isolate=NO\nisolate_network=NO\npasv_enable=YES\nsyslog_enable=NO\nxferlog_enable=YES\n\
         xferlog_std_format=NO\nlog_ftp_protocol=YES\nvsftpd_log_file={}\ndirmessage_enable=NO\n",
        root.display(),
        user(),
        empty.display(),
        dir.join("vsftpd.log").display(),
    );
    if let Some(implicit) = tls {
        let certificate = Certificate::new();
        let cert = dir.join("server.crt");
        let key = dir.join("server.key");
        fs::write(&cert, &certificate.leaf_pem).expect("the certificate is written");
        fs::write(&key, &certificate.key_pem).expect("the key is written");
        fs::write(dir.join("ca.crt"), &certificate.ca_pem).expect("the CA is written");
        text.push_str(&format!(
            "ssl_enable=YES\nallow_anon_ssl=YES\nforce_anon_logins_ssl=YES\n\
             force_anon_data_ssl=YES\nrequire_ssl_reuse=YES\nimplicit_ssl={}\n\
             rsa_cert_file={}\nrsa_private_key_file={}\n",
            if implicit { "YES" } else { "NO" },
            cert.display(),
            key.display(),
        ));
    }
    let config = dir.join("vsftpd.conf");
    fs::write(&config, text).expect("the vsftpd configuration is written");
    config
}

/// A CA and a certificate it signed for `127.0.0.1`, as PEM.
struct Certificate {
    ca_pem: String,
    leaf_pem: String,
    key_pem: String,
}

impl Certificate {
    fn new() -> Self {
        use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
        let ca_key =
            KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key pair is generated");
        let mut ca = CertificateParams::new(Vec::<String>::new()).expect("no names are valid");
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.distinguished_name.push(DnType::CommonName, "interop CA");
        let ca_pem = ca.self_signed(&ca_key).expect("the CA is issued").pem();
        let key =
            KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key pair is generated");
        let issuer = Issuer::from_params(&ca, &ca_key);
        let leaf = CertificateParams::new(vec!["127.0.0.1".to_owned()])
            .expect("the name is valid")
            .signed_by(&key, &issuer)
            .expect("the certificate is issued");
        Self {
            ca_pem,
            leaf_pem: leaf.pem(),
            key_pem: key.serialize_pem(),
        }
    }
}

mod inetd {
    //! A loopback listener that starts one server process per connection, with the socket as its
    //! standard input and output.

    use std::fs::File;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::os::fd::OwnedFd;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    /// The listener, its accepting thread and every server it started.
    pub(crate) struct Inetd {
        pub(crate) port: u16,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        children: Arc<Mutex<Vec<Child>>>,
    }

    impl Inetd {
        /// Listens on a free loopback port and runs `server()` for each connection, with its
        /// standard error appended to `log`.
        pub(crate) fn start(
            server: impl Fn() -> Command + Send + 'static,
            log: std::path::PathBuf,
        ) -> Self {
            let listener =
                TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port is free");
            let port = listener
                .local_addr()
                .expect("the listener has an address")
                .port();
            let stop = Arc::new(AtomicBool::new(false));
            let children = Arc::new(Mutex::new(Vec::new()));
            let thread = {
                let stop = Arc::clone(&stop);
                let children = Arc::clone(&children);
                std::thread::spawn(move || {
                    for socket in listener.incoming() {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(socket) = socket else { continue };
                        let input = OwnedFd::from(socket);
                        let output = input.try_clone().expect("the socket is duplicated");
                        let errors = File::options()
                            .create(true)
                            .append(true)
                            .open(&log)
                            .expect("the server log opens");
                        let child = server()
                            .stdin(Stdio::from(input))
                            .stdout(Stdio::from(output))
                            .stderr(Stdio::from(errors))
                            .spawn()
                            .expect("the server starts");
                        children.lock().expect("the list of servers").push(child);
                    }
                })
            };
            Self {
                port,
                stop,
                thread: Some(thread),
                children,
            }
        }
    }

    impl Drop for Inetd {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // One more connection wakes the accepting thread, which then sees `stop`.
            drop(TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)));
            if let Some(thread) = self.thread.take() {
                drop(thread.join());
            }
            let mut children = self
                .children
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for child in children.iter_mut() {
                drop(child.kill());
                drop(child.wait());
            }
        }
    }
}

/// The settings of an `sftp` block named `partner` on `port`, with `extra` keys.
fn sftp_settings(port: u16, root: &Path, key: &Path, extra: &str) -> String {
    format!(
        "[file_transfer.partner]\nprotocol = \"sftp\"\nhost = \"127.0.0.1\"\nport = {port}\n\
         user = {:?}\nkey_file = {}\nroot = {}\ntimeout = \"30s\"\n{extra}\n\
         [capabilities.file_transfer]\nconnect = [\"partner\"]\n",
        user(),
        toml(key),
        toml(root),
    )
}

/// The settings of an FTP block named `partner` on `port`: `protocol` and `extra` keys.
fn ftp_settings(port: u16, protocol: &str, extra: &str) -> String {
    format!(
        "[file_transfer.partner]\nprotocol = \"{protocol}\"\nhost = \"127.0.0.1\"\nport = {port}\n\
         timeout = \"30s\"\n{extra}\n[capabilities.file_transfer]\nconnect = [\"partner\"]\n"
    )
}

// covers: Core\FileTransfer::open, Core\FileTransfer\Connection::list, Core\FileTransfer\Connection::walk, Core\FileTransfer\Connection::exists, Core\FileTransfer\Connection::metadata, Core\FileTransfer\Connection::readBytes, Core\FileTransfer\Connection::readStream, Core\FileTransfer\Connection::write, Core\FileTransfer\Connection::append, Core\FileTransfer\Connection::move, Core\FileTransfer\Connection::remove, Core\FileTransfer\Connection::makeDirectory, Core\FileTransfer\Connection::removeDirectory, Core\FileTransfer\Connection::setPermissions, Core\FileTransfer\Connection::setModifiedAt, Core\FileTransfer\Connection::close, Core\FileTransfer\Entry::path, Core\FileTransfer\Entry::relativePath, Core\FileTransfer\Entry::name, Core\FileTransfer\Entry::isFile, Core\FileTransfer\Entry::isDirectory, Core\FileTransfer\Entry::size, Core\FileTransfer\Entry::modifiedAt, Core\FileTransfer\Entry::permissions
/// Over OpenSSH, with a pinned Ed25519 host key, an Ed25519 key sign-in and ChaCha20-Poly1305,
/// every member works.
#[test]
fn every_member_works_against_openssh_with_a_pinned_host_key() {
    let Some(tools) = tools() else { return };
    let dir = scratch("sshd-pinned");
    let root = served(&dir);
    let host_key = dir.join("host_ed25519");
    let client_key = dir.join("client_ed25519");
    new_key(&tools, &host_key, "ed25519", "");
    new_key(&tools, &client_key, "ed25519", "");
    let pin = fingerprint(&tools, &host_key.with_extension("pub"));
    let config = sshd_config(
        &dir,
        &host_key,
        &client_key,
        "chacha20-poly1305@openssh.com",
    );
    let sshd = tools.sshd.clone();
    let server = inetd::Inetd::start(
        move || {
            let mut command = nvs_repo::spawn(&sshd, &[]);
            command.arg("-i").arg("-e").arg("-f").arg(&config);
            command
        },
        dir.join("sshd.log"),
    );
    let settings = sftp_settings(
        server.port,
        &root,
        &client_key,
        &format!("host_key = {pin:?}"),
    );
    check(
        &dir,
        &root,
        &settings,
        "modified 1772366400",
        "permissions 384",
        ".log",
    );
}

/// Over OpenSSH, with an RSA host key read from a `known_hosts` file, an encrypted ECDSA key
/// sign-in and AES-GCM, every member works.
#[test]
fn every_member_works_against_openssh_with_known_hosts_and_an_encrypted_key() {
    let Some(tools) = tools() else { return };
    let dir = scratch("sshd-known-hosts");
    let root = served(&dir);
    let host_key = dir.join("host_rsa");
    let client_key = dir.join("client_ecdsa");
    new_key(&tools, &host_key, "rsa", "");
    new_key(&tools, &client_key, "ecdsa", "correct horse");
    let config = sshd_config(
        &dir,
        &host_key,
        &client_key,
        "aes128-gcm@openssh.com,aes256-gcm@openssh.com",
    );
    let sshd = tools.sshd.clone();
    let server = inetd::Inetd::start(
        move || {
            let mut command = nvs_repo::spawn(&sshd, &[]);
            command.arg("-i").arg("-e").arg("-f").arg(&config);
            command
        },
        dir.join("sshd.log"),
    );
    let public = fs::read_to_string(host_key.with_extension("pub")).expect("the host key");
    let known_hosts = dir.join("known_hosts");
    fs::write(
        &known_hosts,
        format!("[127.0.0.1]:{} {public}", server.port),
    )
    .expect("the known_hosts file is written");
    let extra = format!(
        "known_hosts_file = {}\nkey_passphrase = \"correct horse\"",
        toml(&known_hosts)
    );
    let settings = sftp_settings(server.port, &root, &client_key, &extra);
    check(
        &dir,
        &root,
        &settings,
        "modified 1772366400",
        "permissions 384",
        ".log",
    );
}

/// Starts `vsftpd` over `root` with `tls`, and runs [`PROGRAM`] against a block of `protocol`.
fn against_vsftpd(tools: &Tools, case: &str, protocol: &str, tls: Option<bool>) {
    let dir = scratch(case);
    let root = served(&dir);
    let config = vsftpd_config(&dir, &root, tls);
    let vsftpd = tools.vsftpd.clone();
    let server = inetd::Inetd::start(
        move || {
            let mut command = nvs_repo::spawn(&vsftpd, &[]);
            command.arg(&config);
            command
        },
        dir.join("vsftpd-stderr.log"),
    );
    let extra = match tls {
        None => String::new(),
        Some(implicit) => format!(
            "tls = \"{}\"\ntls_ca_file = {}",
            if implicit { "implicit" } else { "explicit" },
            toml(&dir.join("ca.crt"))
        ),
    };
    let settings = ftp_settings(server.port, protocol, &extra);
    // vsftpd has no `MFMT`, and refuses `SITE CHMOD` to an anonymous user.
    check(
        &dir,
        &root,
        &settings,
        "modified refused",
        "permissions refused",
        ".log",
    );
}

/// Over vsftpd with explicit FTPS (`AUTH TLS`), where every data connection must resume the
/// control connection's TLS session, every member works.
#[test]
fn every_member_works_against_vsftpd_over_explicit_ftps() {
    let Some(tools) = tools() else { return };
    against_vsftpd(&tools, "vsftpd-explicit", "ftps", Some(false));
}

/// Over vsftpd with implicit FTPS, where TLS starts at the first byte, every member works.
#[test]
fn every_member_works_against_vsftpd_over_implicit_ftps() {
    let Some(tools) = tools() else { return };
    against_vsftpd(&tools, "vsftpd-implicit", "ftps", Some(true));
}

/// Over vsftpd with anonymous plain FTP, every member works.
#[test]
fn every_member_works_against_vsftpd_over_anonymous_ftp() {
    let Some(tools) = tools() else { return };
    against_vsftpd(&tools, "vsftpd-anonymous", "ftp", None);
}
