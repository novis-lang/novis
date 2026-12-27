//! The sign-in and the SFTP channel against the test server, in one process: every key type and
//! key file format, encrypted keys, `password`, `keyboard-interactive`, the method order, the
//! RSA signature choice, the `sftp` subsystem, flow control both ways, and what the client
//! refuses. The check `ssh-auth` runs this file.
//!
//! The keys under `keys/` were made for these tests with `ssh-keygen` and `openssl genpkey`, and
//! guard nothing. The encrypted ones take the passphrase [`PASSPHRASE`].

use nvs_ssh::server::{Account, HostKey, ServerConfig, ServerEvent, Session};
use nvs_ssh::{
    ChannelEvent, Client, Config, Credentials, Error, HostKeys, PrivateKey, WINDOW, fingerprint,
};

const PASSPHRASE: &[u8] = b"correct horse";

/// Every unencrypted client key, by file name, and the algorithm it signs in with.
const KEYS: [(&str, &str, &str); 7] = [
    ("ed25519", include_str!("keys/ed25519"), "ssh-ed25519"),
    (
        "ecdsa-p256",
        include_str!("keys/ecdsa-p256"),
        "ecdsa-sha2-nistp256",
    ),
    (
        "ecdsa-p384",
        include_str!("keys/ecdsa-p384"),
        "ecdsa-sha2-nistp384",
    ),
    ("rsa", include_str!("keys/rsa"), "rsa-sha2-512"),
    (
        "ed25519.p8.pem",
        include_str!("keys/ed25519.p8.pem"),
        "ssh-ed25519",
    ),
    (
        "ecdsa-p384.p8.pem",
        include_str!("keys/ecdsa-p384.p8.pem"),
        "ecdsa-sha2-nistp384",
    ),
    (
        "rsa.p8.pem",
        include_str!("keys/rsa.p8.pem"),
        "rsa-sha2-512",
    ),
];

const ED25519_ENCRYPTED: &str = include_str!("keys/ed25519-encrypted");
const RSA_ENCRYPTED: &str = include_str!("keys/rsa-encrypted");

fn key(text: &str) -> PrivateKey {
    PrivateKey::from_file(text.as_bytes(), None).expect("the key loads")
}

/// A server with a fresh Ed25519 host key, and the pins a client needs for it.
fn serve(account: Account) -> (Session, HostKeys) {
    let host = HostKey::ed25519().unwrap();
    let pins = HostKeys {
        fingerprints: vec![fingerprint(host.blob())],
        ..HostKeys::default()
    };
    (Session::new(ServerConfig::new(vec![host]), account), pins)
}

/// Hands each side's output to the other until neither has any. An error names its side.
fn pump(client: &mut Client, server: &mut Session) -> Result<(), (&'static str, Error)> {
    for _ in 0..100_000 {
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

fn credentials(password: Option<&str>, key: Option<PrivateKey>) -> Credentials {
    Credentials {
        user: "partner".into(),
        password: password.map(str::to_owned),
        key,
    }
}

/// Signs in and opens the subsystem, or returns the client's error.
fn sign_in(
    account: Account,
    credentials: Credentials,
) -> Result<(Client, Session), (&'static str, Error)> {
    let (mut server, pins) = serve(account);
    let mut client = Client::new(Config::default(), pins, credentials);
    pump(&mut client, &mut server)?;
    Ok((client, server))
}

fn opened(client: &mut Client, server: &mut Session) {
    assert!(client.is_open());
    assert_eq!(client.next_event(), Some(ChannelEvent::Open));
    assert_eq!(
        server.next_event(),
        Some(ServerEvent::Channel(ChannelEvent::Open))
    );
}

fn client_data(client: &mut Client) -> Vec<u8> {
    std::iter::from_fn(|| client.next_event())
        .flat_map(|e| match e {
            ChannelEvent::Data(d) => d,
            _ => Vec::new(),
        })
        .collect()
}

fn server_data(server: &mut Session) -> Vec<u8> {
    std::iter::from_fn(|| server.next_event())
        .flat_map(|e| match e {
            ServerEvent::Channel(ChannelEvent::Data(d)) => d,
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn every_key_type_and_file_format_signs_in_and_opens_sftp() {
    for (name, text, algorithm) in KEYS {
        let key = key(text);
        let mut account = Account::new("partner");
        account.keys = vec![key.blob().to_vec()];
        account.methods = vec!["publickey"];
        let (mut client, mut server) = sign_in(account, credentials(None, Some(key)))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let expected = format!("publickey {algorithm}");
        assert_eq!(server.signed_in_by(), Some(expected.as_str()), "{name}");
        assert_eq!(client.signed_in_by(), Some(expected.as_str()), "{name}");
        opened(&mut client, &mut server);
        client.send(b"hello").unwrap();
        pump(&mut client, &mut server).unwrap();
        assert_eq!(server_data(&mut server), b"hello", "{name}");
        server.send(b"world").unwrap();
        pump(&mut client, &mut server).unwrap();
        assert_eq!(client_data(&mut client), b"world", "{name}");
    }
}

#[test]
fn an_rsa_key_signs_with_the_first_sha2_algorithm_the_server_names() {
    let rsa = |sig_algs: Option<Vec<&'static str>>| {
        let key = key(KEYS[3].1);
        let mut account = Account::new("partner");
        account.keys = vec![key.blob().to_vec()];
        account.sig_algs = sig_algs;
        sign_in(account, credentials(None, Some(key)))
    };
    let (_, server) = rsa(Some(vec!["ssh-rsa", "rsa-sha2-256"])).unwrap();
    assert_eq!(server.signed_in_by(), Some("publickey rsa-sha2-256"));
    let (_, server) = rsa(None).unwrap();
    assert_eq!(server.signed_in_by(), Some("publickey rsa-sha2-512"));
    // A server that checks only `ssh-rsa` is never sent a SHA-1 signature: the key is skipped.
    let (_, error) = rsa(Some(vec!["ssh-rsa", "ssh-ed25519"])).unwrap_err();
    assert!(matches!(error, Error::Auth(_)), "{error:?}");
}

#[test]
fn an_encrypted_key_loads_with_its_passphrase_and_signs_in() {
    for text in [ED25519_ENCRYPTED, RSA_ENCRYPTED] {
        let key = PrivateKey::from_file(text.as_bytes(), Some(PASSPHRASE)).unwrap();
        let mut account = Account::new("partner");
        account.keys = vec![key.blob().to_vec()];
        let (mut client, mut server) = sign_in(account, credentials(None, Some(key))).unwrap();
        opened(&mut client, &mut server);
    }
}

#[test]
fn an_encrypted_key_with_a_wrong_or_missing_passphrase_is_refused() {
    for text in [ED25519_ENCRYPTED, RSA_ENCRYPTED] {
        let wrong = PrivateKey::from_file(text.as_bytes(), Some(b"wrong horse")).unwrap_err();
        assert_eq!(wrong, Error::Key("the key's passphrase is wrong".into()));
        let missing = PrivateKey::from_file(text.as_bytes(), None).unwrap_err();
        assert!(matches!(missing, Error::Key(ref m) if m.contains("no passphrase")));
    }
}

#[test]
fn a_passphrase_beside_an_unencrypted_key_and_an_encrypted_pkcs8_key_are_refused() {
    for (_, text, _) in [KEYS[0], KEYS[4]] {
        let error = PrivateKey::from_file(text.as_bytes(), Some(PASSPHRASE)).unwrap_err();
        assert!(matches!(error, Error::Key(ref m) if m.contains("not encrypted")));
    }
    let pkcs8 =
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\nAAAA\n-----END ENCRYPTED PRIVATE KEY-----\n";
    let error = PrivateKey::from_file(pkcs8.as_bytes(), Some(PASSPHRASE)).unwrap_err();
    assert!(matches!(error, Error::Key(ref m) if m.contains("ssh-keygen -p")));
    let error = PrivateKey::from_file(b"not a key", None).unwrap_err();
    assert!(matches!(error, Error::Key(_)));
}

#[test]
fn a_password_signs_in_and_a_wrong_one_is_sent_once_and_refused() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    let (mut client, mut server) =
        sign_in(account.clone(), credentials(Some("s3cret"), None)).unwrap();
    assert_eq!(server.signed_in_by(), Some("password"));
    opened(&mut client, &mut server);

    account.methods = vec!["password"];
    let (mut server, pins) = serve(account);
    let mut client = Client::new(Config::default(), pins, credentials(Some("wrong"), None));
    let (side, error) = pump(&mut client, &mut server).unwrap_err();
    assert_eq!(side, "client");
    assert!(
        matches!(error, Error::Auth(ref m) if m.contains("partner")),
        "{error:?}"
    );
    assert_eq!(server.attempts(), ["password"]);
}

#[test]
fn a_server_that_offers_only_keyboard_interactive_takes_the_password_there() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    account.methods = vec!["keyboard-interactive"];
    let (mut client, mut server) = sign_in(account, credentials(Some("s3cret"), None)).unwrap();
    assert_eq!(server.signed_in_by(), Some("keyboard-interactive"));
    assert_eq!(server.attempts(), ["password", "keyboard-interactive"]);
    opened(&mut client, &mut server);
}

#[test]
fn a_key_the_server_does_not_know_falls_back_to_the_password() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    let (mut client, mut server) =
        sign_in(account, credentials(Some("s3cret"), Some(key(KEYS[0].1)))).unwrap();
    assert_eq!(server.attempts(), ["publickey ssh-ed25519", "password"]);
    assert_eq!(server.signed_in_by(), Some("password"));
    opened(&mut client, &mut server);
}

#[test]
fn a_server_without_an_sftp_subsystem_ends_the_connection() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    account.sftp = false;
    let (side, error) = sign_in(account, credentials(Some("s3cret"), None)).unwrap_err();
    assert_eq!(side, "client");
    assert!(
        matches!(error, Error::Channel(ref m) if m.contains("sftp")),
        "{error:?}"
    );
}

#[test]
fn a_channel_or_request_the_server_starts_is_refused() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    let (mut client, mut server) = sign_in(account, credentials(Some("s3cret"), None)).unwrap();
    opened(&mut client, &mut server);
    // CHANNEL_OPEN "x11", GLOBAL_REQUEST with a reply wanted, CHANNEL_REQUEST with a reply wanted.
    let mut open = vec![90, 0, 0, 0, 3];
    open.extend_from_slice(b"x11");
    open.extend_from_slice(&[0, 0, 0, 7, 0, 0, 0x10, 0, 0, 0, 0x10, 0]);
    let mut global = vec![80, 0, 0, 0, 4];
    global.extend_from_slice(b"ping");
    global.push(1);
    let mut request = vec![98, 0, 0, 0, 0, 0, 0, 0, 4];
    request.extend_from_slice(b"ping");
    request.push(1);
    for message in [open, global, request] {
        server.send_message(message).unwrap();
    }
    pump(&mut client, &mut server).unwrap();
    let others: Vec<u8> = std::iter::from_fn(|| server.next_event())
        .filter_map(|e| match e {
            ServerEvent::Other(m) => Some(m[0]),
            ServerEvent::Channel(_) => None,
        })
        .collect();
    assert_eq!(others, [92, 82, 100]);
    assert!(client.is_open());
}

/// A server that never answers the client's `KEXINIT` may still send requests, and each one that
/// wants a reply adds a message to what waits for the new keys.
#[test]
fn requests_from_a_server_that_leaves_a_rekey_open_end_the_connection() {
    // CHANNEL_OPEN, GLOBAL_REQUEST with a reply wanted, CHANNEL_REQUEST with a reply wanted.
    let open = vec![90, 0, 0, 0, 0, 0, 0, 0, 7];
    let global = vec![80, 0, 0, 0, 0, 1];
    let request = vec![98, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    for message in [open, global, request] {
        let mut account = Account::new("partner");
        account.password = Some("s3cret".into());
        let (mut server, pins) = serve(account);
        let config = Config {
            rekey_after_bytes: 16 * 1024,
            ..Config::default()
        };
        let mut client = Client::new(config, pins, credentials(Some("s3cret"), None));
        pump(&mut client, &mut server).unwrap();
        opened(&mut client, &mut server);
        // An SSH_MSG_IGNORE takes the client past its threshold. The server never reads the
        // KEXINIT that follows.
        let mut ignored = vec![2, 0, 0, 0x40, 0];
        ignored.resize(ignored.len() + 0x4000, 0);
        server.send_message(ignored).unwrap();
        client.feed(&server.take_output()).unwrap();
        assert!(client.has_output(), "the client started a key exchange");
        let ended = (0..1_000).find_map(|sent| {
            server.send_message(message.clone()).unwrap();
            client
                .feed(&server.take_output())
                .err()
                .map(|error| (sent, error))
        });
        let (sent, error) = ended.expect("the client ends the connection");
        assert_eq!(sent, 256, "message {}", message[0]);
        assert!(
            matches!(error, Error::Protocol(ref m) if m.contains("key exchange")),
            "{error:?}"
        );
    }
}

#[test]
fn data_larger_than_the_window_flows_both_ways_in_order() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    let (mut client, mut server) = sign_in(account, credentials(Some("s3cret"), None)).unwrap();
    opened(&mut client, &mut server);
    let big: Vec<u8> = (0..5 * WINDOW / 2)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();

    client.send(&big).unwrap();
    // The server's window takes the first 2 MiB; the rest waits until the server takes data.
    assert!(client.pending() > 0);
    let mut received = Vec::new();
    while received.len() < big.len() {
        pump(&mut client, &mut server).unwrap();
        received.extend(server_data(&mut server));
    }
    assert_eq!(received, big);
    assert_eq!(client.pending(), 0);

    server.send(&big).unwrap();
    let mut received = Vec::new();
    while received.len() < big.len() {
        pump(&mut client, &mut server).unwrap();
        received.extend(client_data(&mut client));
    }
    assert_eq!(received, big);
}

#[test]
fn data_past_the_window_ends_the_connection() {
    let mut account = Account::new("partner");
    account.password = Some("s3cret".into());
    let (mut client, mut server) = sign_in(account, credentials(Some("s3cret"), None)).unwrap();
    opened(&mut client, &mut server);
    // One byte more than the whole window, as CHANNEL_DATA to channel 0 in parts of 128 KiB,
    // each inside the transport's packet bound, without waiting for the window to be granted.
    let len = WINDOW + 1;
    let part = 128 * 1024;
    let mut sent = 0;
    while sent < len as usize {
        let n = part.min(len as usize - sent);
        let mut message = vec![94, 0, 0, 0, 0];
        message.extend_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
        message.resize(message.len() + n, 0);
        server.send_message(message).unwrap();
        sent += n;
    }
    let (side, error) = pump(&mut client, &mut server).unwrap_err();
    assert_eq!(side, "client");
    assert!(
        matches!(error, Error::Protocol(ref m) if m.contains("window")),
        "{error:?}"
    );
}
