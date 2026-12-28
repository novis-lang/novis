//! The four TLS relaxations from outside the process, on every outbound client but HTTP
//! (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`): a block key or a program option
//! that relaxes the check, under its `[capabilities.tls]` grant, completes a handshake with a peer
//! the strict check would refuse, and a connection opened that way never serves one that verifies.
//!
//! Each case runs the built `nvs run` with a settings file of its own, as
//! `crates/nvs-cli/tests/client_roots.rs` does, against a loopback [`Peer`]. The peer reports
//! whether each handshake completed, and a completed handshake is the pass: the protocol after it
//! fails, because the peer closes the connection at once, except where [`Opening::PostgresStartup`]
//! completes PostgreSQL's startup too. A database case is named `db_*`, so the database stage's
//! check runs those alone. SQL Server is proven beside its handshake, in
//! `crates/nvs-db/src/tds/prelogin.rs`, and MariaDB shares MySQL's cases. Every other case runs
//! each of [`CLIENTS`] — an `[ldap.<name>]`, a `[mail.<name>]`, an `[imap.<name>]`, an `ftps`
//! `[file_transfer.<name>]` and a `[cache.shared]` block — against a peer that speaks TLS from its first byte, and a block key
//! with no grant fails the boot before any of them connects.

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, PublicKeyData as _,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest as _, Sha256};

/// How long a peer waits on one read, and a case waits on the peer's report.
const BOUND: Duration = Duration::from_secs(30);

/// A server certificate, its private key, and the `sha256//` pin of its public key.
struct Leaf {
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    pin: String,
}

/// The `sha256//` pin of `key`'s SubjectPublicKeyInfo, computed from `rcgen`'s own encoding.
fn pin_of(key: &KeyPair) -> String {
    format!(
        "sha256//{}",
        base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(key.subject_public_key_info()))
    )
}

/// A self-signed certificate for `127.0.0.1`. No CA a client trusts issued it.
fn self_signed() -> Leaf {
    let issued = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
        .expect("the certificate is issued");
    Leaf {
        cert: issued.cert.der().clone(),
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der())),
        pin: pin_of(&issued.signing_key),
    }
}

/// A certificate authority made for one case, and its certificate as PEM.
struct Ca {
    params: CertificateParams,
    key: KeyPair,
    pem: String,
}

impl Ca {
    /// A CA whose common name is `name`.
    fn new(name: &str) -> Self {
        let key =
            KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key pair is generated");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("no names are valid");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name.push(DnType::CommonName, name);
        let pem = params
            .self_signed(&key)
            .expect("the CA certificate is issued")
            .pem();
        Self { params, key, pem }
    }

    /// A leaf certificate for `names`, signed by this CA.
    fn leaf(&self, names: &[&str]) -> Leaf {
        let key =
            KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key pair is generated");
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let issuer = Issuer::from_params(&self.params, &self.key);
        let cert = CertificateParams::new(names)
            .expect("the names are valid")
            .signed_by(&key, &issuer)
            .expect("the leaf certificate is issued");
        Leaf {
            cert: cert.der().clone(),
            pin: pin_of(&key),
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        }
    }
}

/// What a client sends before its TLS handshake, and what the peer does after it.
#[derive(Clone, Copy)]
enum Opening {
    /// PostgreSQL's eight-byte `SSLRequest`, which the peer answers with `S`.
    Postgres,
    /// [`Opening::Postgres`], and then the startup exchange of a `trust` server, so the connection
    /// opens and stays open.
    PostgresStartup,
    /// MySQL's greeting offering `CLIENT_SSL`, and then the client's `SSLRequest` packet.
    MySql,
    /// Nothing: TLS from the first byte, as `ldaps://`, `rediss://` and the `tls = "implicit"` of
    /// mail, IMAP and FTPS speak it.
    Tls,
}

/// A loopback TLS server. Each connection's outcome arrives on [`Peer::outcome`]: `Ok` for a
/// handshake that completed, and the server's error for one that did not.
struct Peer {
    addr: SocketAddr,
    pin: String,
    outcome: crossbeam_channel::Receiver<Result<(), String>>,
}

impl Peer {
    /// Binds a free loopback port and serves every connection with `leaf` on a thread of its own.
    fn start(leaf: Leaf, opening: Opening) -> Self {
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                nvs_host::tls::classical_provider(),
            ))
            .with_safe_default_protocol_versions()
            .expect("the provider speaks the default versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf.cert], leaf.key)
            .expect("the certificate and its key match"),
        );
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let addr = listener
            .local_addr()
            .expect("a bound socket has an address");
        let (sender, outcome) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let config = Arc::clone(&config);
                let sender = sender.clone();
                thread::spawn(move || serve(stream, &config, opening, &sender));
            }
        });
        Self {
            addr,
            pin: leaf.pin,
            outcome,
        }
    }

    /// The outcome of the next connection, waited on for up to [`BOUND`]. A client that never
    /// connected is an `Err` too.
    fn next(&self) -> Result<(), String> {
        self.outcome
            .recv_timeout(BOUND)
            .unwrap_or_else(|_| Err("no connection arrived".to_owned()))
    }

    fn port(&self) -> u16 {
        self.addr.port()
    }
}

/// Serves one connection: reads `opening`'s bytes, completes a TLS handshake, reports it on
/// `sender`, and then completes PostgreSQL's startup where `opening` says so.
fn serve(
    mut stream: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    opening: Opening,
    sender: &crossbeam_channel::Sender<Result<(), String>>,
) {
    let shaken = handshake(&mut stream, config, opening);
    let conn = match shaken {
        Ok(conn) => {
            drop(sender.send(Ok(())));
            conn
        }
        Err(error) => {
            drop(sender.send(Err(error)));
            return;
        }
    };
    if let Opening::PostgresStartup = opening {
        drop(startup(rustls::StreamOwned::new(conn, stream)));
    }
}

/// Reads `opening`'s bytes from `stream` and completes a TLS handshake on it.
fn handshake(
    stream: &mut TcpStream,
    config: &Arc<rustls::ServerConfig>,
    opening: Opening,
) -> Result<rustls::ServerConnection, String> {
    stream
        .set_read_timeout(Some(BOUND))
        .map_err(|error| error.to_string())?;
    match opening {
        Opening::Postgres | Opening::PostgresStartup => {
            let mut request = [0_u8; 8];
            stream
                .read_exact(&mut request)
                .map_err(|error| format!("no SSLRequest: {error}"))?;
            stream.write_all(b"S").map_err(|error| error.to_string())?;
        }
        Opening::MySql => {
            stream
                .write_all(&mysql_greeting())
                .map_err(|error| error.to_string())?;
            let mut header = [0_u8; 4];
            stream
                .read_exact(&mut header)
                .map_err(|error| format!("no SSLRequest: {error}"))?;
            let len =
                usize::from(header[0]) | usize::from(header[1]) << 8 | usize::from(header[2]) << 16;
            let mut payload = vec![0_u8; len];
            stream
                .read_exact(&mut payload)
                .map_err(|error| format!("a short SSLRequest: {error}"))?;
        }
        Opening::Tls => {}
    }
    let mut conn =
        rustls::ServerConnection::new(Arc::clone(config)).map_err(|error| error.to_string())?;
    while conn.is_handshaking() {
        conn.complete_io(stream)
            .map_err(|error| format!("the handshake failed: {error}"))?;
    }
    Ok(conn)
}

/// A MySQL 8 protocol-10 greeting, framed as packet 0, that offers `CLIENT_SSL` and
/// `caching_sha2_password`.
fn mysql_greeting() -> Vec<u8> {
    // Every capability of the lower 26 bits: the client claims back only the ones it has.
    let capabilities: u32 = 0x03FF_FFFF;
    let caps = capabilities.to_le_bytes();
    let mut payload = vec![10_u8];
    payload.extend_from_slice(b"8.0.36\0");
    payload.extend_from_slice(&7_u32.to_le_bytes());
    payload.extend_from_slice(b"abcdefgh\0");
    payload.extend_from_slice(&caps[..2]);
    payload.push(0xFF);
    payload.extend_from_slice(&2_u16.to_le_bytes());
    payload.extend_from_slice(&caps[2..]);
    payload.push(21);
    payload.extend_from_slice(&[0_u8; 10]);
    payload.extend_from_slice(b"ijklmnopqrst\0");
    payload.extend_from_slice(b"caching_sha2_password\0");
    let len = u32::try_from(payload.len()).expect("a greeting is short");
    let mut packet = len.to_le_bytes()[..3].to_vec();
    packet.push(0);
    packet.extend_from_slice(&payload);
    packet
}

/// PostgreSQL's startup as a `trust` server answers it, and then reads until the client leaves.
fn startup(mut tls: impl Read + Write) -> std::io::Result<()> {
    let mut len = [0_u8; 4];
    tls.read_exact(&mut len)?;
    let rest = usize::try_from(u32::from_be_bytes(len))
        .unwrap_or(0)
        .saturating_sub(4);
    let mut message = vec![0_u8; rest];
    tls.read_exact(&mut message)?;

    let mut out = Vec::new();
    out.extend_from_slice(b"R");
    out.extend_from_slice(&8_u32.to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes());
    let status = b"server_version\x0016.0\0";
    out.extend_from_slice(b"S");
    out.extend_from_slice(&u32::try_from(4 + status.len()).unwrap_or(0).to_be_bytes());
    out.extend_from_slice(status);
    out.extend_from_slice(b"K");
    out.extend_from_slice(&12_u32.to_be_bytes());
    out.extend_from_slice(&1_u32.to_be_bytes());
    out.extend_from_slice(&2_u32.to_be_bytes());
    out.extend_from_slice(b"Z");
    out.extend_from_slice(&5_u32.to_be_bytes());
    out.extend_from_slice(b"I");
    tls.write_all(&out)?;
    tls.flush()?;

    let mut sink = [0_u8; 512];
    while tls.read(&mut sink)? > 0 {}
    Ok(())
}

/// What one `nvs run` printed on standard output and standard error.
struct Ran {
    out: String,
}

/// Writes `settings` as `nvs.toml` and `program` as `main.nvs` into `dir`, beside each `(name,
/// text)` of `files`, and runs `nvs run main.nvs` there.
fn run(dir: &Path, settings: &str, program: &str, files: &[(&str, &str)]) -> Ran {
    fs::write(dir.join("nvs.toml"), settings).expect("the settings file is written");
    fs::write(dir.join("main.nvs"), program).expect("the program is written");
    for (name, text) in files {
        fs::write(dir.join(name), text).expect("the file is written");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .arg("run")
        .arg("main.nvs")
        .current_dir(dir)
        .env_remove("NOVIS_NO_INIT")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    Ran {
        out: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    }
}

/// A directory of the case's own, locked to this account so its settings file and PEM files pass
/// the ownership check.
fn scratch(case: &str) -> nvs_repo::Scratch {
    nvs_repo::scratch_private(&format!("client-relax-{case}"))
}

/// `[tls.client]` trusting `ca.pem` alone when `roots` is set, every `[capabilities.tls]` grant for
/// loopback, and the grants every case needs to reach loopback.
fn settings(dir: &Path, roots: bool, rest: &str) -> String {
    let grants = "[capabilities.tls]\nanchors = [\"127.0.0.1\"]\npin = [\"127.0.0.1\"]\n\
                  any_name = [\"127.0.0.1\"]\ninsecure = [\"127.0.0.1\"]\n\n";
    reach(dir, roots, &format!("{grants}{rest}"))
}

/// [`settings`] with no `[capabilities.tls]` grant at all.
fn reach(dir: &Path, roots: bool, rest: &str) -> String {
    let block = if roots {
        format!(
            "[tls.client]\nroots = ['{}']\n\n",
            dir.join("ca.pem").display()
        )
    } else {
        String::new()
    };
    format!(
        "{block}[capabilities.net]\nconnect = [\"127.0.0.1\"]\ninternal = [\"127.0.0.1\"]\n\n{rest}"
    )
}

/// A `[db.main]` block for `driver` at `peer`, with the `relax` lines, and its grant.
fn db_block(driver: &str, peer: &Peer, relax: &str) -> String {
    format!(
        "[db.main]\ndriver = \"{driver}\"\nhost = \"127.0.0.1\"\nport = {}\nuser = \"app\"\n\
         password = \"Example-Pw1\"\ndatabase = \"app\"\n{relax}\n[capabilities.db]\nconnect = [\"main\"]\n",
        peer.port()
    )
}

/// The `[capabilities.db]` grant `Core\Db::open` needs for loopback.
const DB_OPEN_GRANT: &str = "[capabilities.db]\nopen = [\"127.0.0.1\"]\n";

/// `Core\Db::open`'s settings for `driver` at `peer`, with the `relax` fields.
fn open_settings(driver: &str, peer: &Peer, relax: &str) -> String {
    format!(
        "{{ driver: Core\\Db\\Driver::{driver}, host: '127.0.0.1', port: {}, database: 'app', \
         user: 'app', password: 'Example-Pw1'{relax} }}",
        peer.port()
    )
}

/// Runs `call` and prints the message of what it throws, after `failed: `.
fn program(call: &str) -> String {
    format!(
        "<?nvs\ntry {{\n    {call}\n    echo \"done\\n\";\n}} catch (Throwable $error) {{\n    \
         echo 'failed: ', $error->message, \"\\n\";\n}}\n"
    )
}

/// Queries `[db.main]`.
const DB_CONNECT: &str = "Core\\Db::connect('main')->query('select 1', []);";

/// Asserts that the peer completed a handshake, and shows what the run printed if not.
fn completed(peer: &Peer, what: &str, ran: &Ran) {
    if let Err(error) = peer.next() {
        panic!(
            "{what} did not reach the peer: {error}\nthe run printed: {}",
            ran.out
        );
    }
}

/// Asserts that a client connected to `peer`, that no handshake completed, and that the call threw.
fn refused(peer: &Peer, what: &str, ran: &Ran) {
    let outcome = peer
        .outcome
        .recv_timeout(BOUND)
        .unwrap_or_else(|_| panic!("{what} never connected: {}", ran.out));
    assert!(
        outcome.is_err(),
        "{what} completed a handshake with a peer it must refuse: {}",
        ran.out
    );
    assert!(
        ran.out.contains("failed: ") && !ran.out.contains("done"),
        "the call of {what} did not throw: {}",
        ran.out
    );
}

/// Runs a `[db.main]` block for each of `drivers` against a fresh peer from `peer`, with the
/// `relax` line `relax` writes for that peer, and asserts each handshake completed.
fn block_reaches(
    case: &str,
    drivers: &[(&str, Opening)],
    peer: impl Fn(Opening) -> (Peer, Option<String>),
    relax: impl Fn(&Peer) -> String,
) {
    for (driver, opening) in drivers {
        let dir = scratch(&format!("{case}-{driver}"));
        let (peer, ca) = peer(*opening);
        let files: Vec<(&str, &str)> = ca.iter().map(|pem| ("ca.pem", pem.as_str())).collect();
        let ran = run(
            &dir,
            &settings(&dir, ca.is_some(), &db_block(driver, &peer, &relax(&peer))),
            &program(DB_CONNECT),
            &files,
        );
        completed(
            &peer,
            &format!("a {driver} block with `{}`", relax(&peer).trim()),
            &ran,
        );
    }
}

/// The drivers each block case runs: PostgreSQL, and MySQL and MariaDB over one opening.
const DRIVERS: &[(&str, Opening)] = &[
    ("postgres", Opening::Postgres),
    ("mysql", Opening::MySql),
    ("mariadb", Opening::MySql),
];

/// A self-signed peer, which no CA a client trusts issued.
fn self_signed_peer(opening: Opening) -> (Peer, Option<String>) {
    (Peer::start(self_signed(), opening), None)
}

/// Without a relaxation, a database block refuses the self-signed peer the cases below reach.
#[test]
fn db_a_verifying_block_refuses_a_self_signed_peer() {
    for (driver, opening) in DRIVERS {
        let dir = scratch(&format!("verifying-{driver}"));
        let peer = Peer::start(self_signed(), *opening);
        let ran = run(
            &dir,
            &settings(&dir, false, &db_block(driver, &peer, "")),
            &program(DB_CONNECT),
            &[],
        );
        refused(&peer, &format!("a {driver} block"), &ran);
    }
}

/// Without a relaxation, a database block refuses a certificate that a trusted CA issued for
/// another name.
#[test]
fn db_a_verifying_block_refuses_a_peer_named_otherwise() {
    for (driver, opening) in DRIVERS {
        let dir = scratch(&format!("other-name-{driver}"));
        let ca = Ca::new("Example Roots CA");
        let peer = Peer::start(ca.leaf(&["db.example.com"]), *opening);
        let ran = run(
            &dir,
            &settings(&dir, true, &db_block(driver, &peer, "")),
            &program(DB_CONNECT),
            &[("ca.pem", &ca.pem)],
        );
        refused(&peer, &format!("a {driver} block"), &ran);
    }
}

/// `tls_pin` on a database block accepts a self-signed peer whose key it names.
#[test]
fn db_a_block_tls_pin_reaches_a_self_signed_peer() {
    block_reaches("pin", DRIVERS, self_signed_peer, |peer| {
        format!("tls_pin = \"{}\"\n", peer.pin)
    });
}

/// `tls_verify = false` on a database block accepts a self-signed peer.
#[test]
fn db_a_block_tls_verify_false_reaches_a_self_signed_peer() {
    block_reaches("insecure", DRIVERS, self_signed_peer, |_| {
        "tls_verify = false\n".to_owned()
    });
}

/// `tls_verify_host = false` on a database block accepts a certificate a trusted CA issued for
/// another name.
#[test]
fn db_a_block_tls_verify_host_false_reaches_a_peer_named_otherwise() {
    block_reaches(
        "any-name",
        DRIVERS,
        |opening| {
            let ca = Ca::new("Example Roots CA");
            let peer = Peer::start(ca.leaf(&["db.example.com"]), opening);
            (peer, Some(ca.pem))
        },
        |_| "tls_verify_host = false\n".to_owned(),
    );
}

/// Each of `Core\Db::open`'s four TLS options reaches a peer the strict check refuses, under its
/// grant: `tlsCa` a CA no root lists, `tlsPin` and `tlsVerify` a self-signed peer, and
/// `tlsVerifyHost` a certificate for another name.
#[test]
fn db_open_tls_options_reach_their_peers() {
    for (driver, opening) in [("Postgres", Opening::Postgres), ("MySql", Opening::MySql)] {
        let dir = scratch(&format!("open-{driver}"));
        let roots = Ca::new("Example Roots CA");
        let own = Ca::new("Example Own CA");
        let anchored = Peer::start(own.leaf(&["127.0.0.1"]), opening);
        let pinned = Peer::start(self_signed(), opening);
        let any_name = Peer::start(roots.leaf(&["db.example.com"]), opening);
        let insecure = Peer::start(self_signed(), opening);
        let calls = [
            (&anchored, format!(", tlsCa: '{}'", own.pem)),
            (&pinned, format!(", tlsPin: '{}'", pinned.pin)),
            (&any_name, ", tlsVerifyHost: false".to_owned()),
            (&insecure, ", tlsVerify: false".to_owned()),
        ];
        let body: String = calls
            .iter()
            .map(|(peer, relax)| {
                program(&format!(
                    "Core\\Db::open({});",
                    open_settings(driver, peer, relax)
                ))
                .trim_start_matches("<?nvs\n")
                .to_owned()
            })
            .collect();
        let ran = run(
            &dir,
            &settings(&dir, true, DB_OPEN_GRANT),
            &format!("<?nvs\n{body}"),
            &[("ca.pem", &roots.pem)],
        );
        for (peer, relax) in &calls {
            let option = relax
                .split(':')
                .next()
                .unwrap_or_default()
                .trim_start_matches(", ");
            completed(
                peer,
                &format!("`Core\\Db::open` with `{option}` over {driver}"),
                &ran,
            );
        }
    }
}

/// A relaxed connection is never drawn for a call that verifies: `Core\Db::open` with `tlsVerify:
/// false` opens a connection to a self-signed peer and keeps it, and the same open without the
/// option makes a connection of its own, whose handshake fails.
#[test]
fn db_a_verifying_open_is_never_served_a_relaxed_connection() {
    let dir = scratch("pool");
    let peer = Peer::start(self_signed(), Opening::PostgresStartup);
    let relaxed = open_settings("Postgres", &peer, ", tlsVerify: false");
    let verifying = open_settings("Postgres", &peer, "");
    let program = format!(
        "<?nvs\nvar $relaxed = Core\\Db::open({relaxed});\necho \"relaxed opened\\n\";\n\
         try {{\n    var $verifying = Core\\Db::open({verifying});\n    echo \"verifying opened\\n\";\n\
         }} catch (Throwable $error) {{\n    echo 'failed: ', $error->message, \"\\n\";\n}}\n"
    );
    let ran = run(&dir, &settings(&dir, false, DB_OPEN_GRANT), &program, &[]);
    completed(&peer, "the relaxed open", &ran);
    assert!(
        ran.out.contains("relaxed opened"),
        "the relaxed open did not open: {}",
        ran.out
    );
    assert!(
        peer.next().is_err(),
        "the verifying open completed a handshake with a self-signed peer: {}",
        ran.out
    );
    assert!(
        ran.out.contains("failed: ") && !ran.out.contains("verifying opened"),
        "the verifying open was served the relaxed connection: {}",
        ran.out
    );
}

/// A client other than a database: the block it writes for a peer with the `relax` lines in it,
/// and the call that opens a connection to it.
struct Client {
    /// The block's own prefix, as the boot error names a key: `ldap.corp` for `[ldap.corp]`.
    prefix: &'static str,
    block: fn(&Peer, &str) -> String,
    call: &'static str,
}

/// LDAP over `ldaps://`, SMTP, IMAP and FTPS with `tls = "implicit"`, and the shared cache over
/// `rediss://`.
const CLIENTS: &[Client] = &[
    Client {
        prefix: "ldap.corp",
        block: ldap_block,
        call: "echo Core\\Ldap::connect('corp')->whoami();",
    },
    Client {
        prefix: "mail.shop",
        block: mail_block,
        call: "Core\\Mail::send('shop', ['anna@example.com'], 'Hello', 'Hello');",
    },
    Client {
        prefix: "imap.inbox",
        block: imap_block,
        call: "Core\\Imap::open('inbox');",
    },
    Client {
        prefix: "file_transfer.partner",
        block: file_transfer_block,
        call: "Core\\FileTransfer::open('partner');",
    },
    Client {
        prefix: "cache.shared",
        block: cache_block,
        call: "Core\\Cache::shared()->get('key');",
    },
];

/// An `[ldap.corp]` block at `peer` with the `relax` lines, and its grant.
fn ldap_block(peer: &Peer, relax: &str) -> String {
    format!(
        "[ldap.corp]\nurl = \"ldaps://127.0.0.1:{}\"\nbase = \"DC=example,DC=test\"\n\
         user = \"CN=Reader,DC=example,DC=test\"\npassword = \"Example-Pw1\"\ntimeout = \"5s\"\n\
         {relax}\n[capabilities.ldap]\nconnect = [\"corp\"]\n",
        peer.port()
    )
}

/// A `[mail.shop]` relay at `peer` over implicit TLS with the `relax` lines, and its grant.
fn mail_block(peer: &Peer, relax: &str) -> String {
    format!(
        "[mail.shop]\nhost = \"127.0.0.1\"\nport = {}\ntls = \"implicit\"\n\
         from = \"shop@example.com\"\ntimeout = \"5s\"\n{relax}\n\
         [capabilities.mail]\nsend = [\"shop\"]\n",
        peer.port()
    )
}

/// An `[imap.inbox]` mailbox at `peer` over implicit TLS with the `relax` lines, and its grant.
fn imap_block(peer: &Peer, relax: &str) -> String {
    format!(
        "[imap.inbox]\nhost = \"127.0.0.1\"\nport = {}\ntls = \"implicit\"\n\
         user = \"anna@example.com\"\npassword = \"Example-Pw1\"\ntimeout = \"5s\"\n{relax}\n\
         [capabilities.imap]\nconnect = [\"inbox\"]\n",
        peer.port()
    )
}

/// A `[file_transfer.partner]` server at `peer` over implicit FTPS with the `relax` lines, and its
/// grant.
fn file_transfer_block(peer: &Peer, relax: &str) -> String {
    format!(
        "[file_transfer.partner]\nprotocol = \"ftps\"\nhost = \"127.0.0.1\"\nport = {}\n\
         tls = \"implicit\"\ntimeout = \"5s\"\n{relax}\n\
         [capabilities.file_transfer]\nconnect = [\"partner\"]\n",
        peer.port()
    )
}

/// A `[cache.shared]` store at `peer` over `rediss://` with the `relax` lines, and its grant.
fn cache_block(peer: &Peer, relax: &str) -> String {
    format!(
        "[cache.shared]\nurl = \"rediss://127.0.0.1:{}\"\ntimeout = \"5s\"\n{relax}\n\
         [capabilities.cache]\nshared = true\n",
        peer.port()
    )
}

/// Runs each of [`CLIENTS`] against a fresh peer from `peer`, with the lines `relax` writes for
/// that peer, and asserts each handshake completed.
fn client_reaches(
    case: &str,
    peer: impl Fn() -> (Peer, Option<String>),
    relax: impl Fn(&Peer) -> String,
) {
    for client in CLIENTS {
        let dir = scratch(&format!("{case}-{}", client.prefix));
        let (peer, ca) = peer();
        let files: Vec<(&str, &str)> = ca.iter().map(|pem| ("ca.pem", pem.as_str())).collect();
        let ran = run(
            &dir,
            &settings(&dir, ca.is_some(), &(client.block)(&peer, &relax(&peer))),
            &program(client.call),
            &files,
        );
        completed(
            &peer,
            &format!("`[{}]` with `{}`", client.prefix, relax(&peer).trim()),
            &ran,
        );
    }
}

/// A self-signed peer that speaks TLS from its first byte.
fn self_signed_tls_peer() -> (Peer, Option<String>) {
    self_signed_peer(Opening::Tls)
}

/// Without a relaxation, every client refuses the self-signed peer the cases below reach.
#[test]
fn a_verifying_client_refuses_a_self_signed_peer() {
    for client in CLIENTS {
        let dir = scratch(&format!("verifying-{}", client.prefix));
        let peer = Peer::start(self_signed(), Opening::Tls);
        let ran = run(
            &dir,
            &settings(&dir, false, &(client.block)(&peer, "")),
            &program(client.call),
            &[],
        );
        refused(&peer, &format!("`[{}]`", client.prefix), &ran);
    }
}

/// Without a relaxation, every client refuses a certificate that a trusted CA issued for another
/// name.
#[test]
fn a_verifying_client_refuses_a_peer_named_otherwise() {
    for client in CLIENTS {
        let dir = scratch(&format!("other-name-{}", client.prefix));
        let ca = Ca::new("Example Roots CA");
        let peer = Peer::start(ca.leaf(&["mail.example.com"]), Opening::Tls);
        let ran = run(
            &dir,
            &settings(&dir, true, &(client.block)(&peer, "")),
            &program(client.call),
            &[("ca.pem", &ca.pem)],
        );
        refused(&peer, &format!("`[{}]`", client.prefix), &ran);
    }
}

/// `tls_pin` on every client block accepts a self-signed peer whose key it names.
#[test]
fn a_client_tls_pin_reaches_a_self_signed_peer() {
    client_reaches("pin", self_signed_tls_peer, |peer| {
        format!("tls_pin = \"{}\"\n", peer.pin)
    });
}

/// `tls_verify = false` on every client block accepts a self-signed peer.
#[test]
fn a_client_tls_verify_false_reaches_a_self_signed_peer() {
    client_reaches("insecure", self_signed_tls_peer, |_| {
        "tls_verify = false\n".to_owned()
    });
}

/// `tls_verify_host = false` on every client block accepts a certificate a trusted CA issued for
/// another name.
#[test]
fn a_client_tls_verify_host_false_reaches_a_peer_named_otherwise() {
    client_reaches(
        "any-name",
        || {
            let ca = Ca::new("Example Roots CA");
            let peer = Peer::start(ca.leaf(&["mail.example.com"]), Opening::Tls);
            (peer, Some(ca.pem))
        },
        |_| "tls_verify_host = false\n".to_owned(),
    );
}

/// A relaxation key on a client block with no `[capabilities.tls]` grant fails the boot, naming the
/// key and the grant, so the program never runs.
#[test]
fn a_client_relaxation_without_its_grant_fails_at_boot() {
    for client in CLIENTS {
        let dir = scratch(&format!("ungranted-{}", client.prefix));
        let peer = Peer::start(self_signed(), Opening::Tls);
        let ran = run(
            &dir,
            &reach(&dir, false, &(client.block)(&peer, "tls_verify = false\n")),
            &program(client.call),
            &[],
        );
        let key = format!("`{}.tls_verify`", client.prefix);
        assert!(
            ran.out.contains("E0601") && ran.out.contains(&key) && ran.out.contains("tls.insecure"),
            "`[{}]` did not fail at boot naming {key} and `tls.insecure`: {}",
            client.prefix,
            ran.out
        );
        assert!(
            !ran.out.contains("done") && !ran.out.contains("failed: "),
            "the program ran: {}",
            ran.out
        );
    }
}

/// Each of `Core\Ldap::open`'s four TLS options reaches a peer the strict check refuses, under its
/// grant: `tlsCa` a CA no root lists, `tlsPin` and `tlsVerify` a self-signed peer, and
/// `tlsVerifyHost` a certificate for another name.
#[test]
fn ldap_open_tls_options_reach_their_peers() {
    let dir = scratch("ldap-open");
    let roots = Ca::new("Example Roots CA");
    let own = Ca::new("Example Own CA");
    let anchored = Peer::start(own.leaf(&["127.0.0.1"]), Opening::Tls);
    let pinned = Peer::start(self_signed(), Opening::Tls);
    let any_name = Peer::start(roots.leaf(&["ldap.example.com"]), Opening::Tls);
    let insecure = Peer::start(self_signed(), Opening::Tls);
    let calls = [
        (&anchored, format!(", tlsCa: '{}'", own.pem)),
        (&pinned, format!(", tlsPin: '{}'", pinned.pin)),
        (&any_name, ", tlsVerifyHost: false".to_owned()),
        (&insecure, ", tlsVerify: false".to_owned()),
    ];
    let body: String = calls
        .iter()
        .map(|(peer, relax)| {
            program(&format!(
                "echo Core\\Ldap::open({{ url: 'ldaps://127.0.0.1:{}', \
                 user: 'CN=Reader,DC=example,DC=test', password: 'Example-Pw1', \
                 timeout: Core\\Time\\Duration::seconds(5){relax} }})->whoami();",
                peer.port()
            ))
            .trim_start_matches("<?nvs\n")
            .to_owned()
        })
        .collect();
    let ran = run(
        &dir,
        &settings(&dir, true, "[capabilities.ldap]\nopen = [\"127.0.0.1\"]\n"),
        &format!("<?nvs\n{body}"),
        &[("ca.pem", &roots.pem)],
    );
    for (peer, relax) in &calls {
        let option = relax
            .split(':')
            .next()
            .unwrap_or_default()
            .trim_start_matches(", ");
        completed(peer, &format!("`Core\\Ldap::open` with `{option}`"), &ran);
    }
}
