Every TLS connection that fails, outbound or inbound, ends in a message that says what happened with
the values its reader can check, who can fix it, and the fix. One classifier in `nvs_host::tls`
decides the cause, as a `Diagnosis`, and one renderer in `crates/nvs-stdlib/src/tls_fix.rs` words it
against the `Settings` of the connection, so no client words a cause its own way.

**A message has three parts, in this order.** What happened, with the values: the host and port, the
dates, the names, the hash. Then who can fix it. Then the fix: the setting with its block, or the
action. A thrown message is a diagnostic, so it follows AGENTS.md § *Text an end user reads*: no
sentence over 25 words, no dash joining two sentences, no "refused", no internals and no `rustls`
variant name. The fixer is one of three, named in words the reader knows:

- **this host's `nvs.toml`**: the person who runs this Novis server;
- **the program**: the code that made the call, for an address or an option the program wrote;
- **the server's operator**: the person who runs the remote server.

A cause with two likely fixers names both, the likelier one first. Three messages show the tone:

```text
Core\Http\Client::get: the TLS connection to `api.example.com` failed. The server's certificate expired
on 2026-11-01 at 00:00 UTC, and this host's clock reads 2026-11-29 at 08:15 UTC. The server's
operator must renew the certificate. If the clock of this host is wrong, the person who runs this host
must correct it.
```

```text
Core\Mail::send: the TLS connection to `smtp.example.com` failed. The server sent only its own
certificate, without the intermediate CA certificate that links it to a trusted CA. The server's
operator must configure the full certificate chain. A browser may still open the site, because
browsers download the missing certificate themselves.
```

```text
Core\Ldap::connect: the TLS connection to `dc.example.com` failed. The server's public key is
`sha256//AbC…=`, and `[ldap.corp] tls_pin` names a different key. If the server's operator changed
the key, confirm the new value with them, then set `tls_pin` to it. Otherwise, another server is
answering at this address.
```

**The causes.** The outbound clients are `Core\Http\Client`, `Core\Mail`, `Core\Imap`,
`Core\FileTransfer`, `Core\Ldap`, `Core\Db`, the shared cache and the mail OAuth token fetch. A
driver that keeps a failure beside its own error, as `nvs-ldap`'s does, keeps the `Diagnosis`.

| `Diagnosis` | Comes from | Fixer and fix |
|---|---|---|
| `UntrustedCa` | `UnknownIssuer`, and the server sent an intermediate or the leaf's issuer is not its subject | this host: the block's `tls_ca_file`, `[tls.client] roots`, or the program's `tlsCa` |
| `SelfSigned` | `UnknownIssuer`, and the leaf's issuer is its subject | this host: `tls_pin` under its grant, or the certificate in a CA file |
| `MissingIntermediate` | `UnknownIssuer`, the server sent no intermediate, and the leaf's issuer is not its subject | the server's operator: serve the full chain |
| `OtherName(names)` | `NotValidForName`; the names the certificate is for | this host or the program: the setting that holds the address, never a CA setting |
| `Expired { not_after, now }` | `Expired`, `ExpiredContext` | the server's operator renews; then this host's clock |
| `NotYetValid { not_before, now }` | `NotValidYet`, `NotValidYetContext` | this host's clock; then the server's operator |
| `Revoked` | `Revoked` | the server's operator |
| `BadCertificate(Flaw)` | `BadSignature`, `UnsupportedSignatureAlgorithm`, `BadEncoding`, `InvalidPurpose` and `UnhandledCriticalExtension`, each its own `Flaw` | the server's operator |
| `PinMismatch { presented }` | the pin verifier; the presented `sha256//` hash | this host or the program, after confirming the key with the server's operator |
| `NotTls` | `InvalidMessage`, a corrupt message, or a record that is not TLS; the caller adds the host and port | this host or the program: the port, the scheme or the `tls` mode |
| `ClosedDuringHandshake` | the peer's end of stream, a reset or a `close_notify` during the handshake | both: a wrong port first, then a version or cipher the server does not accept |
| `TimedOut` | the handshake's `TimedOut` | both: the network, or a server that does not answer on this port |
| `VersionNotAccepted { floor }` | alert `ProtocolVersion`, `ServerDoesNotSupportTls12Or13`, the version variants of `PeerIncompatible` | the server's operator; this host when `[tls.client] min_version` is above `1.2` |
| `NoCommonCipher` | `NoCipherSuitesInCommon`, alert `HandshakeFailure` or `InsufficientSecurity` | the server's operator |
| `ClientCertificateRequired` | the server asked for a certificate this host had none to send, then any alert or close | the program for HTTP (`identity`); no setting on this host for the other clients |
| `Other(text)` | every case the rows above do not name | the `rustls` text, worded as a failure this host did not expect |

A server that offers no TLS when the connection needs it is not a handshake failure, and no handshake
runs. It is `NotOffered(Upgrade)`, one `Upgrade` per protocol with what the server answered: no
`STARTTLS` capability (SMTP, IMAP), `AUTH TLS` answered with an error (FTP), StartTLS answered with an
LDAP result, an `SSLRequest` answered `N`, `E` or another byte (PostgreSQL), a greeting without
`CLIENT_SSL` with every missing capability in words (MySQL, MariaDB), and a `PRELOGIN` encryption byte
that is not "on" or "required" (SQL Server). A driver outside `nvs-stdlib` returns it through
`nvs_host::tls::not_offered`, so `diagnosis()` reads it like any other cause.

Its message names the server's operator, and the setting the server's own manual gives where the
protocol has one: `ssl = on` with `ssl_cert_file` and `ssl_key_file` for PostgreSQL, `ssl_cert` and
`ssl_key` for MySQL and MariaDB, and `Force Encryption` with a certificate for SQL Server. Where this
host can reach the same server over implicit TLS, the message names that too: the block's
`tls = "implicit"` with the usual port (465 for SMTP, 993 for IMAP, 990 for FTP), or an `ldaps://`
URL on 636. An `SSLRequest` answered with an error or an unknown byte names the address setting,
because the port may belong to another kind of server. An LDAP block whose URL did not start TLS moves
on to its next URL, like one that did not answer.

**How the chain-aware cases are found.** `crates/nvs-host/src/tls/diagnosis.rs` holds the classifier.
The verifier `floored` builds, the pin verifier `PresentedKey` and `AnyName` are each wrapped in one
verifier that delegates every call unchanged. Only when the inner verifier returns `UnknownIssuer` does
the wrapper read the `end_entity` and `intermediates` it was given, and return
`CertificateError::Other` carrying a `Diagnosis`, which `diagnosis()` reads back. A `BadSignature`
on a leaf that is its own issuer is `SelfSigned` too: the verifier found a trusted anchor with the
leaf's name, and that anchor's key did not sign it. The pin verifier
returns `PinMismatch` with the presented hash in place of `ApplicationVerificationFailure`. Every other
case is read off the `rustls` error or the socket's error kind. Every error a handshake returns carries
its `Diagnosis`, with its `io::ErrorKind` and its text unchanged. A test checks that the wrapper
accepts and rejects exactly the certificates the inner verifier does, and that a caller reads the same
text.

The one change on the wire: for an unknown issuer, a failed pin and a self-signed leaf reported as a
bad signature, the alert this client sends the server is `certificate_unknown`, where `rustls` sent
`unknown_ca`, `access_denied` and `decrypt_error`. `rustls` derives
the alert from the error, and the error is what carries the cause.

**How a demanded client certificate is found.** `rustls` gives a client-certificate resolver no
connection, so each handshake that presents no identity copies its configuration and installs a
resolver of its own, which sends no certificate and records that the server asked. An alert or a
close after that ask is `ClientCertificateRequired`, and so is a `certificate_required` alert without
it. `NvsTls` reads the record when a handshake fails, or when the first read after it fails, because in
TLS 1.3 the server's alert arrives on that first read.

**Printing the presented pin hash is safe.** It is the hash of a public key the server sends to
everyone. The message says to confirm the new value with the server's operator, because a server that
answers with another key may be somebody else, as the SFTP host-key message says.

**The classifier is reviewed against one `rustls` version.** Every `rustls` error enum is
`#[non_exhaustive]`, so the match cannot be exhaustive and `Other(text)` catches what the table does
not name. A test reads the workspace `Cargo.lock` with `include_str!` and asserts the locked `rustls`
version is the one the classifier was reviewed against. A `rustls` update turns it red, and the
session that makes it reads the new variants into the table and updates the version in the test.

**The inbound listeners say what a wrong connection is.**

- **The debug viewer's TLS port** reads the first byte of each connection. A byte that cannot start a
  TLS record (`0x16`) and is an ASCII letter gets a plain-text `400` that says to open the `https://`
  address, then the connection closes. A failed handshake writes one line to the viewer's stderr with
  the client's address and the cause.
- **A named certificate or key file that does not exist** keeps the fallback to the generated
  certificate, and the warning says that browsers warn about the generated certificate and names
  `[debug] tls_cert_file`. At start, a certificate that has expired, expires within 14 days or is not
  for the bind address gets a warning naming its date or its names.
- **The plain HTTP listener** answers the bare `400` it gives any head it cannot read. When that head
  starts with `0x16 0x03`, it also logs a warning: a client started a TLS handshake on a plain HTTP
  port, Novis does not accept TLS itself, and the proxy in front must connect to `http://`. The check
  runs only on the path that already rejected the head: `hyper` answers the `400` itself, and the
  connection's read buffer still starts with the two bytes. The accept loop writes the line, because
  a connection is a child task and cannot reach the loop's log.
- **Each of those log lines is limited to one a minute per listener**, and the next line says how
  many were not written: two atomics per listener, nothing that grows with traffic. The server keeps
  them per listener on each core, as every accept loop's state is.

**What it costs** (`rule:programs/memory-priority`). A successful handshake pays one call through the
wrapping verifier. One that presents no identity also pays one copy of the client configuration with
its own resolver: a few hundred bytes and four allocations per connection, freed with it. A failed
handshake pays one parse of the leaf it already received and one message. The inbound checks run on
paths that already failed. Nothing is cached and nothing grows with traffic.

**Declined:**
- **Downloading a missing intermediate (AIA), as browsers do.** It adds an outbound request to a
  handshake, to an address the server chose. The message names the server's fix instead.
- **Suggesting `tls_verify = false` in any message.** A hint must not steer a reader to the widest
  relaxation (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
- **Accepting TLS in the production server.** `rule:http-server/two-deployments-and-nothing-a-proxy-owns`
  declines it. The listener only says what happened.
- **Stopping `nvs debug` when a named certificate file is missing.** Setup is order-independent, and
  the viewer still needs its token.
- **A message that prints the `rustls` variant name** where the table names the cause.
- **A cause worded inside a driver crate.** Only `tls_fix` knows the block's name and the setting
  that holds the address, and a second wording drifts from the first.
- **One shared resolver with a thread-local record.** It saves the copy of the configuration, but a
  handshake parks inside `rustls`, and another task on the same core can overwrite the record. A
  copy per connection is correct by construction.
