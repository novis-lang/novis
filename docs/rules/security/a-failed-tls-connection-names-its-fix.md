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
Core\Http\Client::get: the TLS connection to `api.example.com` failed. Its certificate expired on
2026-11-01 at 00:00 UTC. The server's operator must renew the certificate. If that date is still in
the future, the clock of this host is wrong.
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
| `BadCertificate(what)` | `BadSignature`, `UnsupportedSignatureAlgorithm`, `BadEncoding` and the other certificate variants | the server's operator |
| `PinMismatch { presented }` | the pin verifier; the presented `sha256//` hash | this host or the program, after confirming the key with the server's operator |
| `NotTls { host, port }` | `InvalidMessage`, a corrupt message, or a record that is not TLS | this host or the program: the port, the scheme or the `tls` mode |
| `ClosedDuringHandshake` | `UnexpectedEof` from the handshake | both: a wrong port first, then a version or cipher the server does not accept |
| `TimedOut` | the handshake's `TimedOut` | both: the network, or a server that does not answer on this port |
| `VersionNotAccepted { floor }` | alert `ProtocolVersion`, `ServerDoesNotSupportTls12Or13`, the version variants of `PeerIncompatible` | the server's operator; this host when `[tls.client] min_version` is above `1.2` |
| `NoCommonCipher` | `NoCipherSuitesInCommon`, alert `HandshakeFailure` or `InsufficientSecurity` | the server's operator |
| `ClientCertificateRequired` | the server asked for a certificate this host had none to send, then any alert or close | the program for HTTP (`identity`); no setting on this host for the other clients |
| `Other(text)` | every case the rows above do not name | the `rustls` text, worded as a failure this host did not expect |

A server that offers no TLS when the connection needs it (no `STARTTLS` capability, no `AUTH TLS`, an
`SSLRequest` answered `N`, a MySQL server without `CLIENT_SSL`, a SQL Server `PRELOGIN` without
encryption, an LDAP server that rejects StartTLS) is not a handshake failure, and its message names
the setting that holds the `tls` mode and the server's operator, who can turn TLS on.

**How the chain-aware cases are found.** The verifier `verifying` builds, the pin verifier
`PresentedKey` and `AnyName` are each wrapped in one verifier that delegates every call unchanged.
Only when the inner verifier returns an error does the wrapper read the `end_entity` and
`intermediates` it was given, with `leaf()`, and return `CertificateError::Other` carrying a
`Diagnosis`, which `diagnosis()` reads back. The pin verifier returns `PinMismatch` with the presented
hash in place of `ApplicationVerificationFailure`. A test checks that the wrapper accepts and rejects
exactly the certificates the inner verifier does.

**How a demanded client certificate is found.** Every client configuration without an identity gets
a client-certificate resolver that sends no certificate and records that the server asked. `NvsTls`
reads the record when a handshake fails, or when the first read after it fails, because in TLS 1.3 the
server's alert arrives on that first read.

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
  runs only on the path that already rejected the head.
- **Each of those log lines is limited to one a minute per listener**, and the next line says how
  many were not written: two atomics per listener, nothing that grows with traffic.

**What it costs** (`rule:programs/memory-priority`). A successful handshake pays one call through the
wrapping verifier and one resolver that is never asked. A failed one pays one parse of the leaf it
already received and one message. The inbound checks run on paths that already failed. Nothing is
cached and nothing grows with traffic.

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
