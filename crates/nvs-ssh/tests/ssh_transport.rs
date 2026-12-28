//! The SSH transport against the test server, in one process: every key exchange with every
//! cipher, the hybrid post-quantum exchange and its value lengths, every host-key algorithm, the host-key pins, strict key exchange, rekeying and the
//! packet bound. The check `ssh-transport` runs this file.

use nvs_ssh::server::{HostKey, ServerConfig};
use nvs_ssh::{
    CIPHERS, Config, Error, Event, HOST_KEY_ALGORITHMS, HostKeys, KEY_EXCHANGES, MAX_PACKET,
    Transport, fingerprint,
};

const RSA_HOST_KEY: &[u8] = include_bytes!("keys/rsa-host.p8.der");

/// Hands each side's output to the other until neither has any. An error names its side.
fn pump(client: &mut Transport, server: &mut Transport) -> Result<(), (&'static str, Error)> {
    for _ in 0..10_000 {
        let to_server = client.take_output();
        let to_client = server.take_output();
        if to_server.is_empty() && to_client.is_empty() {
            return Ok(());
        }
        if !to_server.is_empty() {
            server.feed(&to_server).map_err(|e| ("server", e))?;
        }
        if !to_client.is_empty() {
            client.feed(&to_client).map_err(|e| ("client", e))?;
        }
    }
    panic!("the two sides never went quiet");
}

fn pinned(keys: &[&HostKey]) -> HostKeys {
    HostKeys {
        fingerprints: keys.iter().map(|k| fingerprint(k.blob())).collect(),
        ..HostKeys::default()
    }
}

fn events(side: &mut Transport) -> Vec<Event> {
    std::iter::from_fn(|| side.next_event()).collect()
}

fn messages(side: &mut Transport) -> Vec<Vec<u8>> {
    events(side)
        .into_iter()
        .filter_map(|e| match e {
            Event::Message(m) => Some(m),
            Event::Ready => None,
        })
        .collect()
}

/// A connected pair, both sides past their first key exchange.
fn connect(
    config: ServerConfig,
    host_keys: HostKeys,
    client_config: Config,
) -> (Transport, Transport) {
    let mut server = Transport::server(config);
    let mut client = Transport::client(client_config, host_keys);
    pump(&mut client, &mut server).expect("the key exchange completes");
    assert_eq!(events(&mut client), [Event::Ready]);
    assert_eq!(events(&mut server), [Event::Ready]);
    (client, server)
}

fn round_trip(client: &mut Transport, server: &mut Transport) {
    client.send(vec![200, 1, 2, 3]).unwrap();
    server.send(vec![201, 4, 5]).unwrap();
    pump(client, server).unwrap();
    assert_eq!(messages(server), [vec![200, 1, 2, 3]]);
    assert_eq!(messages(client), [vec![201, 4, 5]]);
}

#[test]
fn every_key_exchange_completes_with_every_cipher() {
    for kex in KEY_EXCHANGES {
        for cipher in CIPHERS {
            let key = HostKey::ed25519().unwrap();
            let pins = pinned(&[&key]);
            let mut config = ServerConfig::new(vec![key]);
            config.kex = vec![kex];
            config.ciphers = vec![cipher];
            let (mut client, mut server) = connect(config, pins, Config::default());
            let agreed = client.algorithms().unwrap().clone();
            assert_eq!(
                (agreed.kex, agreed.cipher_out, agreed.cipher_in),
                (kex, cipher, cipher)
            );
            assert!(agreed.strict, "{kex} {cipher}");
            assert_eq!(server.algorithms(), Some(&agreed));
            assert_eq!(client.session_id(), server.session_id());
            round_trip(&mut client, &mut server);
        }
    }
}

/// One clear packet with this payload, as the packets of a first key exchange travel.
fn clear_packet(payload: &[u8]) -> Vec<u8> {
    let mut padding = 8 - (5 + payload.len()) % 8;
    if padding < 4 {
        padding += 8;
    }
    let length = u32::try_from(1 + payload.len() + padding).unwrap();
    let mut out = length.to_be_bytes().to_vec();
    out.push(u8::try_from(padding).unwrap());
    out.extend_from_slice(payload);
    out.resize(out.len() + padding, 0);
    out
}

/// The payloads of the clear packets in `bytes`, after the version line if there is one.
fn clear_payloads(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut at = if bytes.starts_with(b"SSH-") {
        bytes.iter().position(|&b| b == b'\n').unwrap() + 1
    } else {
        0
    };
    let mut payloads = Vec::new();
    while at < bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let padding = usize::from(bytes[at + 4]);
        payloads.push(bytes[at + 5..at + 4 + length - padding].to_vec());
        at += 4 + length;
    }
    payloads
}

/// The SSH `string` at `at`, and moves `at` past it.
fn string(bytes: &[u8], at: &mut usize) -> Vec<u8> {
    let length = u32::from_be_bytes(bytes[*at..*at + 4].try_into().unwrap()) as usize;
    let value = bytes[*at + 4..*at + 4 + length].to_vec();
    *at += 4 + length;
    value
}

/// An SSH `string` with this value.
fn encoded(value: &[u8]) -> Vec<u8> {
    let length = u32::try_from(value.len()).unwrap().to_be_bytes();
    [&length[..], value].concat()
}

#[test]
fn the_hybrid_key_exchange_is_offered_first_and_agreed() {
    const HYBRID: &str = "mlkem768x25519-sha256";
    assert_eq!(KEY_EXCHANGES[0], HYBRID);

    // The client's KEXINIT names the hybrid first: its first name-list follows the 16-byte cookie.
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut server = Transport::server(ServerConfig::new(vec![key]));
    let mut client = Transport::client(Config::default(), pins.clone());
    server.feed(&client.take_output()).unwrap();
    client.feed(&server.take_output()).unwrap();
    let kexinit = &clear_payloads(&client.take_output())[0];
    assert_eq!(kexinit[0], 20);
    let names = string(kexinit, &mut 17);
    assert!(names.starts_with(format!("{HYBRID},").as_bytes()));

    // Two Novis ends agree on it, and a rekey agrees on it again.
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let (mut client, mut server) = connect(ServerConfig::new(vec![key]), pins, Config::default());
    assert_eq!(client.algorithms().unwrap().kex, HYBRID);
    assert_eq!(server.algorithms().unwrap().kex, HYBRID);
    round_trip(&mut client, &mut server);
    client.rekey().unwrap();
    pump(&mut client, &mut server).unwrap();
    assert_eq!(client.key_exchanges(), 2);
    round_trip(&mut client, &mut server);

    // A server without it gets the next exchange on the list.
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut config = ServerConfig::new(vec![key]);
    config.kex.retain(|name| *name != HYBRID);
    let (client, _) = connect(config, pins, Config::default());
    assert_eq!(client.algorithms().unwrap().kex, "curve25519-sha256");
}

#[test]
fn a_hybrid_value_of_the_wrong_length_is_refused() {
    let refused =
        |error: &Error| matches!(error, Error::Protocol(text) if text.contains("not a valid key"));

    // The server refuses a client value that is one byte short or long, or empty.
    for length in [0, 1184 + 31, 1184 + 33] {
        let mut server = Transport::server(ServerConfig::new(vec![HostKey::ed25519().unwrap()]));
        let mut client = Transport::client(Config::default(), HostKeys::default());
        server.feed(&client.take_output()).unwrap();
        client.feed(&server.take_output()).unwrap();
        let payloads = clear_payloads(&client.take_output());
        assert_eq!((payloads[0][0], payloads[1][0]), (20, 30));
        let mut forged = clear_packet(&payloads[0]);
        forged.extend(clear_packet(
            &[&[30][..], &encoded(&vec![7; length])].concat(),
        ));
        let error = server.feed(&forged).unwrap_err();
        assert!(refused(&error), "{length}: {error}");
    }

    // The client refuses a server value that is one byte short.
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut server = Transport::server(ServerConfig::new(vec![key]));
    let mut client = Transport::client(Config::default(), pins);
    server.feed(&client.take_output()).unwrap();
    client.feed(&server.take_output()).unwrap();
    server.feed(&client.take_output()).unwrap();
    let reply = &clear_payloads(&server.take_output())[0];
    assert_eq!(reply[0], 31);
    let mut at = 1;
    let host_key = string(reply, &mut at);
    let value = string(reply, &mut at);
    let signature = string(reply, &mut at);
    assert_eq!(value.len(), 1088 + 32);
    let short = [
        &[31][..],
        &encoded(&host_key),
        &encoded(&value[..value.len() - 1]),
        &encoded(&signature),
    ]
    .concat();
    let error = client.feed(&clear_packet(&short)).unwrap_err();
    assert!(refused(&error), "{error}");
}

#[test]
fn every_host_key_algorithm_signs_and_verifies() {
    let keys = || {
        vec![
            HostKey::ed25519().unwrap(),
            HostKey::ecdsa(false).unwrap(),
            HostKey::ecdsa(true).unwrap(),
            HostKey::rsa(RSA_HOST_KEY).unwrap(),
        ]
    };
    for algorithm in HOST_KEY_ALGORITHMS {
        let keys = keys();
        let pins = pinned(&keys.iter().collect::<Vec<_>>());
        let blobs: Vec<Vec<u8>> = keys.iter().map(|k| k.blob().to_vec()).collect();
        let mut config = ServerConfig::new(keys);
        config.host_key_algorithms = vec![algorithm];
        let (mut client, mut server) = connect(config, pins, Config::default());
        assert_eq!(client.algorithms().unwrap().host_key, algorithm);
        assert!(
            blobs
                .iter()
                .any(|b| Some(b.as_slice()) == client.host_key())
        );
        round_trip(&mut client, &mut server);
    }
}

#[test]
fn a_known_hosts_key_type_is_offered_first() {
    let rsa = HostKey::rsa(RSA_HOST_KEY).unwrap();
    let known = HostKeys {
        keys: vec![rsa.blob().to_vec()],
        ..HostKeys::default()
    };
    let config = ServerConfig::new(vec![HostKey::ed25519().unwrap(), rsa]);
    let (client, _) = connect(config, known, Config::default());
    assert_eq!(client.algorithms().unwrap().host_key, "rsa-sha2-512");
}

/// A scan trusts no key: for each algorithm the server has, it keeps the key the server signed
/// with and disconnects before any key is derived. An algorithm the server lacks fails the key
/// exchange.
#[test]
fn a_scan_reads_each_host_key_and_never_finishes_the_key_exchange() {
    for (algorithm, expected) in [
        ("ssh-ed25519", Some(0)),
        ("ecdsa-sha2-nistp256", Some(1)),
        ("ecdsa-sha2-nistp384", None),
    ] {
        let keys = vec![HostKey::ed25519().unwrap(), HostKey::ecdsa(false).unwrap()];
        let blobs: Vec<Vec<u8>> = keys.iter().map(|k| k.blob().to_vec()).collect();
        let expected = expected.map(|at| &blobs[at]);
        let mut server = Transport::server(ServerConfig::new(keys));
        let mut scan = Transport::scan(algorithm);
        let outcome = pump(&mut scan, &mut server);
        match expected {
            Some(blob) => {
                // The server reads the scan's `DISCONNECT` as the end of the connection.
                if let Err((side, error)) = outcome {
                    assert_eq!(side, "server", "{algorithm}: {error}");
                    assert!(matches!(error, Error::Disconnected { reason: 11, .. }));
                }
                assert_eq!(scan.host_key(), Some(blob.as_slice()), "{algorithm}");
            }
            None => {
                let (side, error) = outcome.unwrap_err();
                assert_eq!(side, "client");
                assert!(matches!(error, Error::Negotiation(_)), "{error}");
                assert!(scan.host_key().is_none());
            }
        }
        assert!(!scan.is_ready(), "{algorithm}");
        assert_eq!(events(&mut scan), [], "{algorithm}");
        assert_eq!(events(&mut server), [], "{algorithm}");
    }
}

/// The whole of what the client offers, so an algorithm that is added is judged here first. None
/// uses SHA-1 or CBC, and every cipher authenticates its packet.
#[test]
fn the_client_offers_these_algorithms_and_no_other() {
    let mut client = Transport::client(Config::default(), HostKeys::default());
    let mut server = Transport::server(ServerConfig::new(vec![HostKey::ed25519().unwrap()]));
    server.feed(&client.take_output()).unwrap();
    client.feed(&server.take_output()).unwrap();
    let offer = &clear_payloads(&client.take_output())[0];
    // The message number and the cookie come first (RFC 4253 § 7.1).
    let mut at = 1 + 16;
    let mut lists = || String::from_utf8(string(offer, &mut at)).unwrap();
    assert_eq!(
        lists(),
        "mlkem768x25519-sha256,curve25519-sha256,curve25519-sha256@libssh.org,\
         ecdh-sha2-nistp256,ecdh-sha2-nistp384,kex-strict-c-v00@openssh.com,ext-info-c",
        "the last two are no key exchange: strict key exchange, and RFC 8308's extensions"
    );
    assert_eq!(
        lists(),
        "ssh-ed25519,ecdsa-sha2-nistp256,ecdsa-sha2-nistp384,rsa-sha2-512,rsa-sha2-256"
    );
    for direction in ["to the server", "to the client"] {
        assert_eq!(
            lists(),
            "chacha20-poly1305@openssh.com,aes256-gcm@openssh.com,aes128-gcm@openssh.com",
            "{direction}"
        );
    }
}

/// A host that copied the public key of a pinned server has no signature of this exchange.
#[test]
fn a_pinned_host_key_with_a_wrong_signature_is_refused() {
    for algorithm in HOST_KEY_ALGORITHMS {
        let key = match algorithm {
            "ssh-ed25519" => HostKey::ed25519().unwrap(),
            "ecdsa-sha2-nistp256" => HostKey::ecdsa(false).unwrap(),
            "ecdsa-sha2-nistp384" => HostKey::ecdsa(true).unwrap(),
            _ => HostKey::rsa(RSA_HOST_KEY).unwrap(),
        };
        let pins = pinned(&[&key]);
        let mut config = ServerConfig::new(vec![key]);
        config.host_key_algorithms = vec![algorithm];
        let mut server = Transport::server(config);
        let mut client = Transport::client(Config::default(), pins);
        server.feed(&client.take_output()).unwrap();
        client.feed(&server.take_output()).unwrap();
        server.feed(&client.take_output()).unwrap();
        let mut reply = clear_payloads(&server.take_output())[0].clone();
        assert_eq!(reply[0], 31);
        // The signature is the reply's last field, so this is one bit of it.
        *reply.last_mut().unwrap() ^= 1;
        let error = client.feed(&clear_packet(&reply)).unwrap_err();
        assert!(
            error.to_string().contains("signature does not verify"),
            "{algorithm}: {error}"
        );
        assert!(!client.is_ready(), "{algorithm}");
        assert!(client.host_key().is_none(), "{algorithm}");
    }
}

#[test]
fn an_unpinned_host_key_is_refused_before_the_keys_are_derived() {
    let other = HostKey::ed25519().unwrap();
    let mut server = Transport::server(ServerConfig::new(vec![HostKey::ed25519().unwrap()]));
    let mut client = Transport::client(Config::default(), pinned(&[&other]));
    let (side, error) = pump(&mut client, &mut server).unwrap_err();
    assert_eq!(side, "client");
    assert!(
        matches!(&error, Error::HostKey(text) if text.contains("not pinned")),
        "{error}"
    );
    assert!(!client.is_ready());
    assert!(client.host_key().is_none());
    assert_eq!(events(&mut client), []);
    assert_eq!(client.send(vec![200]), Err(Error::Closed));
}

#[test]
fn a_revoked_host_key_is_refused_even_when_it_is_pinned() {
    let key = HostKey::ed25519().unwrap();
    let host_keys = HostKeys {
        keys: vec![key.blob().to_vec()],
        revoked: vec![key.blob().to_vec()],
        ..pinned(&[&key])
    };
    let mut server = Transport::server(ServerConfig::new(vec![key]));
    let mut client = Transport::client(Config::default(), host_keys);
    let (_, error) = pump(&mut client, &mut server).unwrap_err();
    assert!(
        matches!(&error, Error::HostKey(text) if text.contains("revoked")),
        "{error}"
    );
}

#[test]
fn a_server_without_strict_key_exchange_is_never_given_chacha20() {
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut config = ServerConfig::new(vec![key]);
    config.strict_kex = false;
    let (client, _) = connect(config, pins, Config::default());
    let agreed = client.algorithms().unwrap();
    assert!(!agreed.strict);
    assert_eq!(agreed.cipher_out, "aes256-gcm@openssh.com");

    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut config = ServerConfig::new(vec![key]);
    config.strict_kex = false;
    config.ciphers = vec!["chacha20-poly1305@openssh.com"];
    let mut server = Transport::server(config);
    let mut client = Transport::client(Config::default(), pins);
    let (side, error) = pump(&mut client, &mut server).unwrap_err();
    assert_eq!(side, "client");
    assert!(matches!(error, Error::Negotiation(_)), "{error}");
}

#[test]
fn under_strict_key_exchange_a_packet_before_kexinit_is_refused() {
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let mut server = Transport::server(ServerConfig::new(vec![key]));
    let mut client = Transport::client(Config::default(), pins);
    server.feed(&client.take_output()).unwrap();
    let out = server.take_output();
    let line_end = out.iter().position(|&b| b == b'\n').unwrap() + 1;
    // An unencrypted SSH_MSG_IGNORE with an empty string: length 12, padding 6.
    let ignore = [0, 0, 0, 12, 6, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut injected = out[..line_end].to_vec();
    injected.extend_from_slice(&ignore);
    injected.extend_from_slice(&out[line_end..]);
    let error = client.feed(&injected).unwrap_err();
    assert!(
        matches!(&error, Error::Protocol(text) if text.contains("first packet")),
        "{error}"
    );
}

#[test]
fn the_client_rekeys_after_its_byte_threshold_and_loses_no_message() {
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let config = Config {
        rekey_after_bytes: 16 * 1024,
        ..Config::default()
    };
    let (mut client, mut server) = connect(ServerConfig::new(vec![key]), pins, config);
    let session = client.session_id().unwrap().to_vec();
    let sent: Vec<Vec<u8>> = (0..64_u8)
        .map(|i| [vec![200, i], vec![i; 1024]].concat())
        .collect();
    let mut received = Vec::new();
    for message in &sent {
        client.send(message.clone()).unwrap();
        pump(&mut client, &mut server).unwrap();
        received.extend(messages(&mut server));
    }
    assert_eq!(received, sent);
    assert!(
        client.key_exchanges() >= 4,
        "{} key exchanges",
        client.key_exchanges()
    );
    assert_eq!(server.key_exchanges(), client.key_exchanges());
    assert_eq!(client.session_id(), Some(session.as_slice()));
    round_trip(&mut client, &mut server);
}

#[test]
fn the_server_may_ask_for_a_rekey_and_a_message_sent_meanwhile_waits() {
    let key = HostKey::ed25519().unwrap();
    let pins = pinned(&[&key]);
    let (mut client, mut server) = connect(ServerConfig::new(vec![key]), pins, Config::default());
    server.rekey().unwrap();
    client.feed(&server.take_output()).unwrap();
    client.send(vec![200, 9]).unwrap();
    pump(&mut client, &mut server).unwrap();
    assert_eq!((client.key_exchanges(), server.key_exchanges()), (2, 2));
    assert_eq!(messages(&mut server), [vec![200, 9]]);
    round_trip(&mut client, &mut server);
}

#[test]
fn a_packet_past_the_bound_is_refused_from_its_length_alone() {
    let mut client = Transport::client(Config::default(), HostKeys::default());
    let length = u32::try_from(MAX_PACKET + 8).unwrap().to_be_bytes();
    let mut bytes = b"SSH-2.0-Peer\r\n".to_vec();
    bytes.extend_from_slice(&length);
    assert_eq!(
        client.feed(&bytes),
        Err(Error::PacketTooLarge(MAX_PACKET + 8))
    );
    assert_eq!(client.feed(b""), Err(Error::Closed));
}

#[test]
fn a_packet_of_padding_alone_is_refused() {
    let mut client = Transport::client(Config::default(), HostKeys::default());
    let mut bytes = b"SSH-2.0-Peer\r\n".to_vec();
    bytes.extend_from_slice(&clear_packet(b""));
    let error = client.feed(&bytes).unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error}");
    assert_eq!(client.feed(b""), Err(Error::Closed));
}

#[test]
fn a_peer_that_is_not_ssh_2_is_refused() {
    let mut client = Transport::client(Config::default(), HostKeys::default());
    let error = client
        .feed(b"a banner line\r\nSSH-1.5-old\r\n")
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error}");
}
