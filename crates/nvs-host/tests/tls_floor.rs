//! What the operator writes in `[tls.client]` holds for every session, also one that a call or a
//! block builds under its own policy (`rule:security/the-client-trust-roots-are-the-operators`).
//!
//! The installed client is one per process, so this case has a test binary of its own.

use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use nvs_host::tls::{CallPolicy, Client, ClientPolicy, NvsIdentity, NvsTls};
use rcgen::PublicKeyData as _;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::version::{TLS12, TLS13};
use rustls::{ServerConfig, ServerConnection, SupportedProtocolVersion};
use sha2::Digest as _;

/// Whether a client under `policy` and `identity` finishes a handshake with a server that has
/// the certificate `issued` and speaks `version` alone.
fn connects(
    issued: &rcgen::CertifiedKey<rcgen::KeyPair>,
    version: &'static SupportedProtocolVersion,
    policy: &CallPolicy,
    identity: Option<&NvsIdentity>,
) -> bool {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der()));
    let config = ServerConfig::builder_with_provider(nvs_host::tls::provider())
        .with_protocol_versions(&[version])
        .expect("the provider speaks the version")
        .with_no_client_auth()
        .with_single_cert(vec![issued.cert.der().clone()], key)
        .expect("the certificate and the key are a pair");
    let door = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let at = door.local_addr().expect("the port that was bound");
    let served = std::thread::spawn(move || {
        let (mut socket, _) = door.accept().expect("the client connects");
        socket
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("the socket takes a bound");
        let mut session = ServerConnection::new(Arc::new(config)).expect("a server session");
        // An error is the refusal that the client reports too.
        while session.is_handshaking() && session.complete_io(&mut socket).is_ok() {}
    });
    let socket = TcpStream::connect(at).expect("the server listens");
    socket
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("the socket takes a bound");
    let opened = NvsTls::over_policy(socket, "localhost", policy, identity).is_ok();
    served.join().expect("the server thread");
    opened
}

#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn the_operators_version_floor_and_roots_hold_under_every_policy() {
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
        .expect("a certificate for the server");
    // The process id keeps two runs at the same time apart.
    let bundle = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("tls-floor-{}.pem", std::process::id()));
    std::fs::write(&bundle, issued.cert.pem()).expect("the bundle is written");
    let client = Client::build(&ClientPolicy {
        roots: vec![bundle.to_str().expect("a UTF-8 path").to_owned()],
        min_version: Some("1.3".to_owned()),
        keylog: None,
    })
    .expect("the operator's client");
    assert!(nvs_host::tls::install(client));

    let own = rcgen::generate_simple_self_signed(vec!["client".to_owned()])
        .expect("a certificate for the client");
    let identity = NvsIdentity::read(own.cert.pem().as_bytes(), &own.signing_key.serialize_der())
        .expect("the client's identity");
    let pin = format!(
        "sha256//{}",
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(
            issued.signing_key.subject_public_key_info()
        ))
    );
    let plain = CallPolicy::default;
    let policies = [
        ("the default", plain()),
        (
            "`tlsCa`",
            CallPolicy {
                anchors: Some(issued.cert.pem()),
                ..plain()
            },
        ),
        (
            "`tlsPin`",
            CallPolicy {
                pins: vec![pin],
                ..plain()
            },
        ),
        (
            "`tlsVerifyHost: false`",
            CallPolicy {
                any_name: true,
                ..plain()
            },
        ),
        (
            "`tlsVerify: false`",
            CallPolicy {
                insecure: true,
                ..plain()
            },
        ),
        ("`tls_ca_file`", CallPolicy::bundled(Some(&bundle))),
        (
            "`tlsMinimumVersion: \"1.2\"`",
            CallPolicy {
                min_version: Some("1.2".to_owned()),
                ..plain()
            },
        ),
    ];
    let mut wrong = Vec::new();
    for (name, policy) in &policies {
        for (who, identity) in [("no identity", None), ("an identity", Some(&identity))] {
            if connects(&issued, &TLS12, policy, identity) {
                wrong.push(format!("{name} with {who} speaks TLS 1.2"));
            }
            if !connects(&issued, &TLS13, policy, identity) {
                wrong.push(format!("{name} with {who} does not reach the server"));
            }
        }
    }
    std::fs::remove_file(&bundle).expect("the bundle is deleted");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
