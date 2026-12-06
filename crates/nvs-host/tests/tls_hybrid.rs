//! The hybrid post-quantum group on both ends of a TLS session
//! (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
//!
//! Each case runs a handshake between a `rustls` client and server in memory, with no socket: the
//! bytes one side writes are the bytes the other reads. The client's first flight is kept, so a
//! case reads the groups and key shares the ClientHello offered.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, HandshakeKind, NamedGroup,
    ProtocolVersion, ServerConfig, ServerConnection, SignatureScheme, SupportedProtocolVersion,
};

/// X25519MLKEM768's code point.
const HYBRID: u16 = 0x11EC;
/// X25519's code point.
const X25519: u16 = 0x001D;

/// A server config over `provider`, with a new self-signed certificate for `localhost`.
fn server(
    provider: Arc<CryptoProvider>,
    versions: &[&'static SupportedProtocolVersion],
) -> Arc<ServerConfig> {
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
        .expect("rcgen could not issue a certificate");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der()));
    Arc::new(
        ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(versions)
            .expect("the provider refused the versions")
            .with_no_client_auth()
            .with_single_cert(vec![issued.cert.der().clone()], key)
            .expect("the certificate and the key did not pair"),
    )
}

/// A client config over the shared provider. It accepts any certificate: these cases are about the
/// key exchange, and the handshake signature is still checked.
fn client(versions: &[&'static SupportedProtocolVersion]) -> Arc<ClientConfig> {
    let provider = nvs_host::tls::provider();
    Arc::new(
        ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(versions)
            .expect("the provider refused the versions")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth(),
    )
}

#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A finished handshake: both ends and the client's first flight.
struct Handshake {
    client: ClientConnection,
    server: ServerConnection,
    hello: Vec<u8>,
}

/// Runs a handshake between `client` and `server` in memory.
fn handshake(client: Arc<ClientConfig>, server: Arc<ServerConfig>) -> Handshake {
    let name = ServerName::try_from("localhost").expect("localhost is a server name");
    let mut client = ClientConnection::new(client, name).expect("the client config was rejected");
    let mut server = ServerConnection::new(server).expect("the server config was rejected");
    let mut hello = Vec::new();
    client
        .write_tls(&mut hello)
        .expect("the client wrote no ClientHello");
    let mut flight = hello.as_slice();
    while !flight.is_empty() {
        server
            .read_tls(&mut flight)
            .expect("the server read failed");
    }
    server
        .process_new_packets()
        .expect("the server refused the ClientHello");
    for _ in 0..10 {
        if !client.is_handshaking() && !server.is_handshaking() {
            break;
        }
        pass(&mut server, &mut client);
        pass(&mut client, &mut server);
    }
    assert!(
        !client.is_handshaking(),
        "the client did not finish its handshake"
    );
    assert!(
        !server.is_handshaking(),
        "the server did not finish its handshake"
    );
    Handshake {
        client,
        server,
        hello,
    }
}

/// Moves every byte `from` has to write into `to`, and lets `to` process them.
fn pass(
    from: &mut impl std::ops::DerefMut<Target = rustls::ConnectionCommon<impl Sized>>,
    to: &mut impl std::ops::DerefMut<Target = rustls::ConnectionCommon<impl Sized>>,
) {
    let mut bytes = Vec::new();
    while from.wants_write() {
        from.write_tls(&mut bytes)
            .expect("a write into memory failed");
    }
    let mut flight = bytes.as_slice();
    while !flight.is_empty() {
        to.read_tls(&mut flight).expect("a read from memory failed");
    }
    to.process_new_packets()
        .expect("a handshake message was refused");
}

/// The extensions of the ClientHello in `record`, as (type, body) pairs.
fn extensions(record: &[u8]) -> Vec<(u16, &[u8])> {
    let u16_at = |at: usize| u16::from_be_bytes([record[at], record[at + 1]]);
    // The record header (5), the handshake header (4), the version (2) and the random (32).
    let mut at = 5 + 4 + 2 + 32;
    at += 1 + usize::from(record[at]); // session id
    at += 2 + usize::from(u16_at(at)); // cipher suites
    at += 1 + usize::from(record[at]); // compression methods
    let end = at + 2 + usize::from(u16_at(at));
    at += 2;
    let mut found = Vec::new();
    while at < end {
        let len = usize::from(u16_at(at + 2));
        found.push((u16_at(at), &record[at + 4..at + 4 + len]));
        at += 4 + len;
    }
    found
}

/// The groups the ClientHello lists in `supported_groups`.
fn offered_groups(hello: &[u8]) -> Vec<u16> {
    let (_, body) = extensions(hello)
        .into_iter()
        .find(|(kind, _)| *kind == 0x000A)
        .expect("the ClientHello has no supported_groups");
    body[2..]
        .chunks(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect()
}

/// The ClientHello's key shares, as (group, length of the share) pairs. Empty without `key_share`.
fn key_shares(hello: &[u8]) -> Vec<(u16, usize)> {
    let Some((_, body)) = extensions(hello)
        .into_iter()
        .find(|(kind, _)| *kind == 0x0033)
    else {
        return Vec::new();
    };
    let mut at = 2;
    let mut shares = Vec::new();
    while at < body.len() {
        let group = u16::from_be_bytes([body[at], body[at + 1]]);
        let len = usize::from(u16::from_be_bytes([body[at + 2], body[at + 3]]));
        shares.push((group, len));
        at += 4 + len;
    }
    shares
}

fn negotiated(handshake: &Handshake) -> (NamedGroup, NamedGroup) {
    let group = |kx: Option<&'static dyn rustls::crypto::SupportedKxGroup>| {
        kx.expect("no key exchange group was negotiated").name()
    };
    (
        group(handshake.client.negotiated_key_exchange_group()),
        group(handshake.server.negotiated_key_exchange_group()),
    )
}

#[test]
fn the_shared_provider_offers_the_hybrid_group_first() {
    let names: Vec<NamedGroup> = nvs_host::tls::provider()
        .kx_groups
        .iter()
        .map(|group| group.name())
        .collect();
    assert_eq!(
        names,
        [
            NamedGroup::X25519MLKEM768,
            NamedGroup::X25519,
            NamedGroup::secp256r1,
            NamedGroup::secp384r1,
        ]
    );

    let done = handshake(
        client(rustls::ALL_VERSIONS),
        server(nvs_host::tls::provider(), rustls::ALL_VERSIONS),
    );
    assert_eq!(
        offered_groups(&done.hello),
        [HYBRID, X25519, 0x0017, 0x0018]
    );
    // The encapsulation key (1184 bytes) and the X25519 key (32 bytes), then a plain X25519 share.
    assert_eq!(key_shares(&done.hello), [(HYBRID, 1184 + 32), (X25519, 32)]);
}

#[test]
fn two_novis_ends_negotiate_the_hybrid_group() {
    let mut done = handshake(
        client(rustls::ALL_VERSIONS),
        server(nvs_host::tls::provider(), rustls::ALL_VERSIONS),
    );
    assert_eq!(
        negotiated(&done),
        (NamedGroup::X25519MLKEM768, NamedGroup::X25519MLKEM768)
    );
    assert_eq!(done.client.handshake_kind(), Some(HandshakeKind::Full));

    // The keys agree: application data written by one end reads back at the other.
    std::io::Write::write_all(&mut done.client.writer(), b"ping")
        .expect("the client could not write");
    pass(&mut done.client, &mut done.server);
    let mut read = [0u8; 4];
    std::io::Read::read_exact(&mut done.server.reader(), &mut read)
        .expect("the server read nothing");
    assert_eq!(&read, b"ping");
}

#[test]
fn a_server_without_the_hybrid_group_gets_x25519_with_no_retry() {
    let done = handshake(
        client(rustls::ALL_VERSIONS),
        server(
            Arc::new(rustls::crypto::ring::default_provider()),
            rustls::ALL_VERSIONS,
        ),
    );
    assert_eq!(negotiated(&done), (NamedGroup::X25519, NamedGroup::X25519));
    assert_eq!(done.client.handshake_kind(), Some(HandshakeKind::Full));
}

#[test]
fn a_tls12_session_never_offers_the_hybrid_group() {
    let done = handshake(
        client(&[&rustls::version::TLS12]),
        server(nvs_host::tls::provider(), rustls::ALL_VERSIONS),
    );
    assert_eq!(
        done.client.protocol_version(),
        Some(ProtocolVersion::TLSv1_2)
    );
    assert_eq!(offered_groups(&done.hello), [X25519, 0x0017, 0x0018]);
    assert_eq!(key_shares(&done.hello), []);
    assert_eq!(negotiated(&done), (NamedGroup::X25519, NamedGroup::X25519));
}
