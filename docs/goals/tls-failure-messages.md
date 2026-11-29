---
looper: 1
title: "every failed TLS connection says what went wrong, who can fix it, and how"
summary: "Reached when every way a TLS connection fails, outbound from Core\\Http\\Client, Core\\Mail, Core\\Imap, Core\\FileTransfer, Core\\Ldap, Core\\Db, the shared cache and the mail OAuth token fetch, and inbound at the nvs debug viewer and the plain HTTP listener, gives a message that names the cause with its values, the side that can fix it (this host's nvs.toml, the program, or the remote server's operator) and the fix: an untrusted CA, a self-signed certificate and a missing intermediate are told apart, an expired or not-yet-valid certificate names its dates and this host's clock, a pin mismatch prints the presented sha256// hash, a plaintext peer, a closed handshake, a version or cipher mismatch and a demanded client certificate each name their fix, and a server that offers no TLS names its setting; one classifier in nvs_host::tls decides the cause, one renderer in tls_fix words it, every message is pinned by a test against a real handshake or a recorded reply, and the rule, the help and a website page say so."
context: [crates/nvs-host/src/tls.rs, crates/nvs-stdlib/src/tls_fix.rs, docs/rules/security/the-client-trust-roots-are-the-operators.md, docs/agent/prose.md]
stages:
  - id: 1
    title: the rule says what every failed TLS connection tells its reader
    status: done
    context: [docs/agent/doc-style.md, docs/rules/security/one-tls-client.md, docs/rules/security/tls-trust-is-relaxed-only-under-a-host-grant.md]
  - id: 2
    title: "nvs_host::tls classifies every handshake failure, from the chain the server sent"
    status: done
  - id: 3
    title: "tls_fix words every cause for every outbound client, and every caller uses it"
    status: done
    context: [crates/nvs-stdlib/src/http/transport.rs, crates/nvs-stdlib/src/mail/oauth.rs, crates/nvs-ldap/src/error.rs]
  - id: 4
    title: a server that offers no TLS names the setting that fixes it
    status: done
    context: [crates/nvs-db/src/pg.rs, crates/nvs-db/src/mysql.rs, crates/nvs-db/src/tds/prelogin.rs, crates/nvs-ldap/src/conn.rs]
  - id: 5
    title: the debug viewer and the plain HTTP listener say what a wrong TLS connection is
    status: done
    context: [crates/nvs-cli/src/debug/secure.rs, crates/nvs-cli/src/debug/listen.rs, crates/nvs-server/src/serve.rs]
  - id: 6
    title: the feature proofs of every feature the messages reached
    status: done
    context: [docs/agent/testing.md, docs/agent/prose.md]
  - id: 7
    title: the help, the reference and a website page say what each TLS failure means
    status: done
    context: [docs/agent/prose.md, website/src/data/changes.json, website/astro.config.ts]
  - id: 8
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: diagnosis
    stage: 2
    name: "every handshake failure a test provokes is classified as its own cause, and the classifier was reviewed against the locked rustls version"
    run: [cargo, test, --lib, tls_diagnosis]
    timeout: 1800
  - id: wording
    stage: 3
    name: "every cause is worded for a block, a block without a CA file and a program, and every wording names its fixer"
    run: [cargo, test, --lib, tls_fix]
    timeout: 1800
  - id: no-tls-offered
    stage: 4
    name: "SMTP, IMAP, FTP, LDAP, PostgreSQL, MySQL and SQL Server each name the fix when the server offers no TLS"
    run: [cargo, test, no_tls_offered]
    timeout: 1800
  - id: inbound
    stage: 5
    name: "the debug viewer answers plain HTTP on its TLS port and logs a failed handshake, and the plain listener logs a TLS handshake"
    run: [cargo, test, tls_on_the_wrong_port]
    timeout: 1800
  - id: proofs
    stage: 6
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, tls-failure-messages]
    timeout: 600
  - id: close
    stage: 8
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, tls-failure-messages]
    timeout: 900
---

# every failed TLS connection says what went wrong, who can fix it, and how

## Why

A TLS failure has many causes on two sides, and the person who reads the message often cannot tell
which side is wrong. Today only two causes get a fix: a certificate from an unknown CA and a
certificate for another name (`crates/nvs-stdlib/src/tls_fix.rs:41`). Every other failure prints the
`rustls` error as it is, after "did not complete —" (`tls_fix.rs:106`) or "was refused and nothing was
sent —" (`crates/nvs-stdlib/src/http/transport.rs:1939`). What a reader sees for the common cases:

- **A server that forgot its intermediate certificate** fails as an unknown issuer, and the advice says
  to add a private CA to this host. Only the server's operator can fix it, and browsers hide the
  mistake because they download the missing certificate themselves.
- **An expired or not-yet-valid certificate** prints `rustls`'s text. Nothing says the server's
  operator must renew it, or that this host's clock may be wrong.
- **A pin mismatch** prints `invalid peer certificate: ApplicationVerificationFailure`, because the pin
  verifier returns that variant (`crates/nvs-host/src/tls.rs:1904`). It does not print the key the
  server presented. The SFTP host-key check does (`crates/nvs-ssh/src/hostkey.rs:65`).
- **A wrong port or scheme** prints `received corrupt message of type InvalidContentType`, or a closed
  connection.
- **A version or cipher mismatch** prints `received fatal alert: ProtocolVersion` or
  `HandshakeFailure`, with no word about `[tls.client] min_version` or the remote side.
- **A server that demands a client certificate** fails with a late alert, and nothing says that this
  host sent none.
- **A server that offers no TLS** is worded well for PostgreSQL (`crates/nvs-db/src/pg.rs:1244`).
  MySQL prints capability bit flags (`crates/nvs-db/src/mysql.rs:1120`), SQL Server a hex byte
  (`crates/nvs-db/src/tds/prelogin.rs:222`), LDAP the server's diagnostic
  (`crates/nvs-ldap/src/conn.rs:312`), and SMTP, IMAP and FTP name no fix
  (`crates/nvs-stdlib/src/mail/smtp.rs:674`, `imap/session.rs:215`, `file_transfer/ftp.rs:422`).
- **The mail OAuth token fetch** skips `tls_fix` entirely (`crates/nvs-stdlib/src/mail/oauth.rs:318`).
- **An HTTP call with its own `tlsCa`** gets no advice for an unknown issuer (`transport.rs:1921`).
- **Inbound**, the `nvs debug` viewer drops every failed handshake without a log line
  (`crates/nvs-cli/src/debug/listen.rs:221`). Plain HTTP sent to its TLS port gets no answer. A TLS
  handshake sent to the plain HTTP listener gets a bare `400` and no log line
  (`crates/nvs-server/src/serve.rs:3407`). That is how a proxy that points at `https://` upstream
  fails.
- **Both fallback wordings break § *Text an end user reads*:** a dash joins two parts, and the HTTP one
  says "was refused".

No test pins the text of any failure but the two with advice. The `nvs-host` tests check only the error
kind.

## Standing decisions

**Every message has three parts, in this order (my call).** What happened, with the values the reader
can check: the dates, the names, the hash, the host and port. Then who can fix it. Then the fix: the
setting with its block, or the action. The fixer is one of three, named in words a reader knows:

- **this host's `nvs.toml`**: the person who runs this Novis server;
- **the program**: the code that made the call, for an address or an option the program wrote;
- **the server's operator**: the person who runs the remote server.

A cause that has two likely sides names both, the likelier one first. The messages follow § *Text an
end user reads* in AGENTS.md, because a thrown message is a diagnostic: no sentence over 25 words, no
dash joining two sentences, no "refused", no internals. The model wordings below are the tone, and
the rule stage may improve them.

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

**One classifier decides the cause, and one renderer words it (my call).** `nvs_host::tls::Refusal`
and `refusal()` (`tls.rs:549`, `tls.rs:558`) become `Diagnosis` and `diagnosis()`, in
`crates/nvs-host/src/tls/diagnosis.rs`. `crate::tls_fix` renders every `Diagnosis` against its
`Settings`. The drivers that keep a refusal beside their own error keep a `Diagnosis` instead
(`crates/nvs-ldap/src/error.rs:162`). The cases are:

| `Diagnosis` | Comes from | Fixer |
|---|---|---|
| `UntrustedCa` | `UnknownIssuer`, the server sent an intermediate or the leaf's issuer is not its subject | this host (`tls_ca_file`, `roots`, `tlsCa`) |
| `SelfSigned` | `UnknownIssuer` and the leaf's issuer is its subject | this host (`tls_pin` under its grant, or the CA file) |
| `MissingIntermediate` | `UnknownIssuer`, the server sent no intermediate, and the leaf's issuer is not its subject | the server's operator |
| `OtherName(names)` | `NotValidForName` (today's `names_presented`) | this host or the program, the setting with the address |
| `Expired { not_after, now }` | `Expired`, `ExpiredContext` | the server's operator, then this host's clock |
| `NotYetValid { not_before, now }` | `NotValidYet`, `NotValidYetContext` | this host's clock, then the server's operator |
| `Revoked` | `Revoked` | the server's operator |
| `BadCertificate(what)` | `BadSignature`, `UnsupportedSignatureAlgorithm`, `BadEncoding` and the other certificate variants | the server's operator |
| `PinMismatch { presented }` | the pin verifier | this host or the program, after confirming with the server's operator |
| `NotTls { host, port }` | `InvalidMessage`, a corrupt message or a record that is not TLS | this host or the program (port, scheme, `tls` mode) |
| `ClosedDuringHandshake` | `UnexpectedEof` from the handshake (`tls.rs:1081`) | both: wrong port first, then a version or cipher the server does not accept |
| `TimedOut` | the handshake's `TimedOut` | both: the network or a server that does not answer on this port |
| `VersionNotAccepted { floor }` | alert `ProtocolVersion`, `ServerDoesNotSupportTls12Or13` and the version variants of `PeerIncompatible` | the server's operator, or this host when `[tls.client] min_version` is above `1.2` |
| `NoCommonCipher` | `NoCipherSuitesInCommon`, alert `HandshakeFailure` or `InsufficientSecurity` | the server's operator |
| `ClientCertificateRequired` | a server that sent a certificate request when this host had none to send, then any alert or close | the program for HTTP (`identity`), else nobody on this host |
| `Other(text)` | every variant above does not name | the `rustls` text, worded as a failure this host did not expect |

**How the chain-aware cases are found (my call).** The verifier `verifying` builds (`tls.rs:2013`), the
pin verifier `PresentedKey` (`tls.rs:1874`) and `AnyName` (`tls.rs:1955`) are wrapped in one verifier
that delegates every call unchanged. Only when the inner verifier returns an error does it read the
`end_entity` and `intermediates` it was given, with `leaf()` (`tls.rs:584`). It returns
`CertificateError::Other` with a `Diagnosis` inside, and `diagnosis()` reads it back. The pin verifier
returns `PinMismatch` with the presented `sha256//` hash in place of `ApplicationVerificationFailure`.
A successful handshake costs one more call through the wrapper and nothing else. A test checks that
the wrapper accepts and rejects exactly the certificates the inner verifier does.

**How `ClientCertificateRequired` is found (my call).** Every client configuration without an
identity gets a client-certificate resolver that sends no certificate and records that the server asked.
`NvsTls` reads the record when a handshake fails, or when the first read after it fails. In TLS 1.3 the
server's alert arrives on that first read. A server that never asks costs nothing.

**Printing the presented pin hash is safe (my call).** It is the hash of a public key the server sends
to everyone. The message says to confirm the new value with the server's operator, because a server
that answers with another key may be somebody else. The SFTP host-key message does the same.

**The rustls version guard (my call).** Every `rustls` error enum is `#[non_exhaustive]` (rustls
0.23.46, `error.rs:16`, `error.rs:143`, `error.rs:333`, `error.rs:374`), so a match cannot be
exhaustive, and `Other(text)` catches what the table does not name. A test reads the workspace
`Cargo.lock` with `include_str!` and asserts the locked `rustls` version is the one the classifier
was reviewed against. A `rustls` update turns it red, and the session that updates `rustls` reads the
new variants into the table and updates the version in the test.

**The inbound listeners (my calls).**

- **The debug viewer's TLS port** reads the first byte of each connection. A byte that cannot start a
  TLS record (`0x16`) and is an ASCII letter gets a plain-text `400` that says to open the `https://`
  address, then the connection closes. A failed handshake writes one line to the viewer's stderr with
  the client's address and the cause.
- **A named certificate or key file that does not exist** keeps today's fallback to the generated
  certificate (`crates/nvs-cli/src/debug/secure.rs:100`), because setup is order-independent. The
  warning says that browsers warn about the generated certificate and names `[debug] tls_cert_file` as
  the fix. At start, a certificate that has expired, expires within 14 days or is not for the bind
  address gets a warning that names its date or its names.
- **The plain HTTP listener** answers the same bare `400` it gives any head it cannot read. When that
  head starts with `0x16 0x03`, it also logs a warning: a client started a TLS handshake on a plain
  HTTP port, Novis does not accept TLS itself, and the proxy in front must connect to `http://`.
  The check runs only on the path that already rejected the head.
- **Both log lines are limited to one a minute per listener.** The next line says how many were not
  written. Two atomics per listener, and nothing grows with traffic.

**What it costs** (`rule:programs/memory-priority`). A successful handshake pays one call through the
wrapping verifier and one resolver that is never asked. A failed one pays one parse of the leaf it
already received and one message. The inbound checks run on paths that already failed. Nothing is
cached and nothing grows with traffic.

**Declined, for the rule's Declined list:**
- **Downloading a missing intermediate (AIA), as browsers do.** It adds an outbound request to a
  handshake, to an address the server chose. The message names the server's fix instead.
- **Suggesting `tls_verify = false` in any hint.** A hint must not steer a reader to the widest
  relaxation (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
- **Accepting TLS in the production server.** `rule:http-server/two-deployments-and-nothing-a-proxy-owns`
  declines it. The listener only says what happened.
- **Stopping `nvs debug` when a named certificate file is missing.** Setup is order-independent, and
  the viewer still needs its token.
- **A message that prints the `rustls` variant name** where the table names the cause.
- **One shared resolver with a thread-local record.** A handshake parks inside `rustls`, and another
  task on the same core can overwrite the record.

**What stage 2 changed in the calls above (my calls, stage 2).**

- **The recording resolver is per connection.** `rustls` gives `ResolvesClientCert::resolve` no
  connection, so `upgraded` copies a configuration with no identity and installs a `Recording` of
  its own. It costs a few hundred bytes and four allocations per connection, freed with it. "A server
  that never asks costs nothing" was not reachable.
- **`NotTls` carries no host or port.** The classifier never sees them, and every caller has both.
  `tls_fix` takes them from the caller.
- **`BadCertificate` carries a `Flaw` enum, not a string,** so no wording lives in `nvs-host`.
- **The floor travels with the configuration.** `config_for` and `anchors()` return the floor beside
  the configuration, and `upgraded` takes it, because `rustls` does not expose a configuration's
  versions.
- **Every handshake error is wrapped in `Diagnosed`, with its kind and text unchanged.** `diagnosis()`
  returns `None` only for an error that did not come from a TLS handshake or session, so a TCP connect
  timeout is never read as a TLS one.
- **The alert to the server changes for two causes.** An unknown issuer and a failed pin now send
  `certificate_unknown`, because `rustls` derives the alert from the error that carries the cause.
- **`MissingIntermediate` also covers a private CA that signs leaves directly.** Both look the same
  from the client. Stage 3 words the server's fix first and the trust setting second.

**What stage 3 changed in the calls above (my calls, stage 3).**

- **`tls_fix`'s API is `explain`, `failure`, `advice`, `connection_failed` and `handshake_failed`,
  and each takes the port.** `explain` returns the sentences after the head for every `Diagnosis`;
  `failure` adds "the TLS connection to `host` failed."; `advice` is `None` for an error that is not
  TLS. An undiagnosed error is worded as `Other` with its text.
- **`Settings` has four kinds.** `Block` gains `mode` (`Some("tls")` for mail, IMAP and FTP, `None`
  for LDAP and the databases). `BlockWithoutCaFile` gains `pin`, false for the token server, whose
  `tls_pin` is the relay's. `Program` carries `own_ca` (the call named `tlsCa`) and `identity` (the
  call takes a client certificate, HTTP only). `Command` is a tool's own call, as `nvs package` sends,
  and names only `[tls.client] roots`; the transport's `Call` gains `tool: bool` to choose it.
- **A self-signed leaf that fails as `BadSignature` is `SelfSigned`.** `rcgen` gives every self-signed
  certificate the same name, so a trusted anchor with that name is found and its key fails. The
  classifier reads the leaf on that error too; the alert becomes `certificate_unknown`.
- **`MissingIntermediate` also says this host does not trust the issuer, and names both
  `tls_ca_file` and `roots` for the private-CA case,** because test fixtures and many private CAs
  sign leaves directly.
- **Every message says "The server's certificate", not "Its certificate",** so it reads alone after
  any head. The rule's three model messages say "Its"; stage 7 aligns them with the code.

**What stage 4 changed in the calls above (my calls, stage 4).**

- **A server that offers no TLS is a `Diagnosis` too: `NotOffered(Upgrade)`.** One `Upgrade` per
  protocol carries what the server answered. The drivers in `nvs-db` return it through
  `nvs_host::tls::not_offered`, and `nvs_ldap::Error::start_tls_failed` keeps it, so the plumbing
  stage 3 built (`advice`, `dial_failed`, `dial_fault`) words it with no new path. SMTP, IMAP and FTP
  call `tls_fix::upgrade_failed`. The error's text and kind are unchanged where a test read them.
- **The message head is the same as a handshake's**, "the TLS connection to `host` failed.", so a
  reader sees one shape for every TLS failure. The port in the SMTP message is the address dialled,
  not the block's `port`, which may be unset.
- **An LDAP block whose URL did not start TLS moves on to its next URL.** Before, `EncryptionRequired`
  stopped the walk like a refused bind, and the message skipped `tls_fix`. A StartTLS refusal keeps
  `$code` unset, as before.
- **The server settings are the ones each manual gives:** PostgreSQL's `ssl = on`, `ssl_cert_file`
  and `ssl_key_file`; MySQL's and MariaDB's `ssl_cert` and `ssl_key`; SQL Server's `Force Encryption`
  in SQL Server Configuration Manager, with a certificate.
- **LDAP, PostgreSQL, MySQL and SQL Server are pinned whole by feeding each `Upgrade` to `explain`**
  (`no_tls_offered_every_directory_and_database_names_its_fix`), and each driver's own
  `no_tls_offered` test checks its answer carries that `Upgrade`. No test server for those protocols
  exists in `nvs-stdlib`. SMTP, IMAP and FTP are pinned end to end against their fake servers.

**What stage 5 changed in the calls above (my calls, stage 5).**

- **The plain listener's check sits after `hyper`'s own parse error, not in `malformed_head`.** A
  ClientHello fails `hyper`'s parse, `hyper` writes the bare `400` itself, and `serve_connection`
  reads `into_parts().read_buf` only on that error. A good request pays nothing.
- **The accept loop writes the server's line, and the limit is per listener per core.** A connection
  is a `'static` child and cannot reach the loop's `report`, so it only counts. The loop writes at its
  next pass, which every connection end wakes. `Listening` gains `address()`, with a default of `None`.
- **The viewer completes its handshake before `hyper`,** so a failure is seen whole. An alert
  `bad_certificate`, `unknown_ca` or `certificate_unknown` from the browser, or a close during the
  handshake, says the browser does not trust the certificate and names `[debug] tls_cert_file`.
- **After the `400`, the viewer reads what the client still sends, up to 2 seconds or 64 KiB,** so
  the close does not reset the connection before the browser reads the answer. It costs the thread
  that connection already has.
- **The certificate warnings parse the leaf with `x509-parser`,** which `nvs-host` already uses, so
  nothing new enters the lock file. A generated certificate's fix is to delete it and its key.

**What stage 6 changed in the calls above (my calls, stage 6).**

- **The `reviewed` proofs of the changed `about.md` are paid in stage 8's newcomer review,** not in
  stage 6. Stage 8 already owns that review, and stage 7's page joins the same batch, so the
  `proofs` check stays red on `reviewed` alone until then.
- **The pin attack uses the compose Redis's TLS port,** because the test compose has no HTTPS
  service and a Novis program cannot serve TLS. A wrong pin fails before any HTTP is sent, so the
  protocol behind the port does not matter.
- **Each client's sentence goes in the `about.md` of the member or block that opens its
  connection,** because no class has an `about.md` of its own.

**What stage 7 changed in the calls above (my calls, stage 7).**

- **The `changed` entry names the nine features `proofs --owed` lists for `reviewed`, not the 33
  `Core\Http` perf features.** Only those nine changed what a reader sees. The other 33 were
  measured again because a shared file's hash moved, and their behaviour did not change.
- **The plain listener's entry is `tools:server/behind-a-proxy-trusted-proxies`,** because its fix
  is the proxy's setting. The viewer's is `tools:cli/the-debug-viewer`.
- **The page lists the inbound messages in one last section,** because the reader who meets them
  runs this host. The help cards were reread and stay true, so none was rewritten.

**Lanes.** Stage 1 first. Stages 2, 3 and 4 run in order: stage 3 renders stage 2's `Diagnosis`, and
stages 3 and 4 both touch `smtp.rs`, `imap/session.rs` and `ftp.rs`. Stage 5 touches only the debug
viewer and `nvs-server`, and can run as a side goal once stage 1 is committed. Stage 6's proof files
are disjoint and go to writing subagents.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage
that does not close in two sessions writes what holds it in the handoff, and the next session splits it.
A cause that a test cannot provoke against a real handshake or a recorded reply after one attempt is
worded from `rustls`'s source, its test feeds the error value to the renderer, and the handoff says so.
No item is added to a stage after it starts.

## Stages

### 1. the rule says what every failed TLS connection tells its reader

- [x] `docs/rules/security/a-failed-tls-connection-names-its-fix.md:1`: the rule, written the way
  `docs/agent/doc-style.md` says, from this file's standing decisions: the three parts of a message,
  the three fixers, the `Diagnosis` table with each cause's fixer and fix, how the chain-aware cases
  and a demanded client certificate are found, the version guard, the inbound listeners, and what it
  costs. Its Declined list is the one above.
- [x] `docs/rules/security/the-client-trust-roots-are-the-operators.md:26`: the paragraph that starts
  "A handshake that fails for a reason a setting fixes" points to the new rule, and "Every other
  handshake failure keeps the error `rustls` gave" is removed. The paragraph is rewritten as a whole.
- [x] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:107`: the viewer's
  TLS paragraph names the plain-HTTP answer, the logged handshake and the certificate warnings.
- [x] `crates/nvs-stdlib/src/tls_fix.rs:1`: the module doc points to the new rule, rewritten as a whole
  (conventions.md § *A comment*).
- [x] `bun nv rules --render`, then `bun nv rules --check` is green.

### 2. nvs_host::tls classifies every handshake failure, from the chain the server sent

**Split:** none, one session.

- [x] `crates/nvs-host/src/tls/diagnosis.rs:1`: `Diagnosis` and `diagnosis()`, replacing `Refusal`
  and `refusal()` (`tls.rs:549`, `tls.rs:558`). `unknown_issuer` and `names_presented` move into it.
  Every user of `Refusal` moves with it: `crates/nvs-ldap/src/error.rs:162`,
  `crates/nvs-stdlib/src/http/transport.rs:1920`, `crates/nvs-stdlib/src/tls_fix.rs:19`.
- [x] `crates/nvs-host/src/tls.rs:2013`: the wrapping verifier over `verifying`'s verifier,
  `PresentedKey` and `AnyName`. `PresentedKey` (`tls.rs:1897`) returns `PinMismatch` with the
  presented hash.
- [x] `crates/nvs-host/src/tls.rs`: the recording client-certificate resolver in every configuration
  without an identity, and `NvsTls` turns a failed handshake or first read into
  `ClientCertificateRequired` when the server asked.
- [x] Rust tests in `diagnosis.rs`, each named with `tls_diagnosis`, each a real handshake against an
  `rcgen` server where it can be: a private CA, a self-signed leaf, a leaf sent without its
  intermediate, another name, expired, not yet valid, a pin mismatch with the presented hash, a
  plaintext server, a server that closes during the handshake, a deadline, a TLS 1.2 server under a
  `1.3` floor, a server that requires a client certificate. A recorded alert record written by a test
  server covers `HandshakeFailure` and `ProtocolVersion` from the server side. The check `diagnosis`
  runs them.
- [x] Rust test `tls_diagnosis_wrapper_changes_no_verdict`: the wrapper accepts and rejects exactly what
  the inner verifier does, for a good chain, each failure above, and a pinned self-signed peer.
- [x] Rust test `tls_diagnosis_was_reviewed_against_the_locked_rustls`: the version guard.

### 3. tls_fix words every cause for every outbound client, and every caller uses it

**Split:** none, one session.

- [x] `crates/nvs-stdlib/src/tls_fix.rs`: one rendering for each `Diagnosis`, for `Settings::Block`,
  `BlockWithoutCaFile` and `Program`. `Settings` gains the key that holds a block's TLS mode where the
  block has one (`[mail.<name>] tls`, `[imap.<name>] tls`, `[file_transfer.<name>] tls`), for `NotTls`.
  `handshake_failed` says "the TLS connection to `host` failed." and never joins the `rustls` text
  with a dash.
- [x] `crates/nvs-stdlib/src/http/transport.rs:1919`: both wordings go through `tls_fix`, "was refused"
  is gone, and a call with `tlsCa` gets `UntrustedCa` worded for `tlsCa`. The `Dialled::Failed` path
  (`transport.rs:1945`) words `ClosedDuringHandshake` and `TimedOut` too.
- [x] `crates/nvs-stdlib/src/mail/oauth.rs:318`: the token fetch goes through `tls_fix` with the
  setting that holds the token server's address.
- [x] Every other caller passes its settings unchanged and gets the new wordings: `mail/smtp.rs:171`,
  `imap/session.rs:160`, `file_transfer/ftp.rs:726`, `ldap/mod.rs:323` and `:577` and `:629`,
  `db/open.rs:204` and `:400` and `:922`, `cache/redis.rs:213`. `crates/nvs-cli/src/package/git.rs`
  reaches it through the HTTP transport, and its program wording is checked to fit `nvs package`.
- [x] Rust tests in `tls_fix.rs`: every `Diagnosis` against each `Settings`, with the whole message
  pinned, and each checked for no dash joining two sentences, no "refused" and no sentence over 25
  words. The check `wording` runs them.
- [x] `crates/nvs-stdlib/src/http/transport.rs:6370`: the test that pins "was refused" pins the new
  text.

### 4. a server that offers no TLS names the setting that fixes it

**Split:** an `Explore` subagent finds every test that pins one of the messages below. Its answer is
`file.rs:NN` and one line each.

- [x] `crates/nvs-stdlib/src/mail/smtp.rs:674` and `crates/nvs-stdlib/src/imap/session.rs:215`: the
  message names both fixes. The server's operator turns on `STARTTLS`, or this host sets the block's
  `tls = "implicit"` with the server's TLS port, usually 465 for SMTP and 993 for IMAP.
- [x] `crates/nvs-stdlib/src/file_transfer/ftp.rs:422`: "refused `AUTH TLS`" is reworded, and the
  message names `tls = "implicit"` with port 990, or the server's operator.
- [x] `crates/nvs-ldap/src/conn.rs:312` and its wrapper in `crates/nvs-stdlib/src/ldap/mod.rs`: a
  StartTLS that fails names an `ldaps://` URL, or the directory's operator.
- [x] `crates/nvs-db/src/pg.rs:1249` and `:1253`: the `E` reply and the unknown byte name the server's
  side, and "refused" is gone.
- [x] `crates/nvs-db/src/mysql.rs:1120`: the missing capabilities are named in words, and a server
  without TLS names the server's setting that turns it on, looked up in the server's own manual.
- [x] `crates/nvs-db/src/tds/prelogin.rs:222`: the encryption byte is named in words, with the server's
  setting that turns encryption on, looked up in the server's own manual.
- [x] One Rust test per protocol, each named with `no_tls_offered`, pinning the whole message. The
  check `no-tls-offered` runs them.

### 5. the debug viewer and the plain HTTP listener say what a wrong TLS connection is

**Split:** two writing subagents side by side, and neither builds: one for the debug viewer
(`crates/nvs-cli/src/debug/`, `crates/nvs-cli/tests/debug_viewer.rs`), one for the plain listener
(`crates/nvs-server/src/serve.rs` and its tests). Each gets this stage and the inbound standing
decision. The session builds once both end.

- [x] `crates/nvs-cli/src/debug/listen.rs:217`: the first-byte check and the plain-text `400` on the
  TLS port, and the logged handshake failure with the client's address and its `Diagnosis`, at most
  one line a minute.
- [x] `crates/nvs-cli/src/debug/secure.rs:100`: the missing-file warning names the fix, and `config()`
  (`secure.rs:135`) words each load failure with the file and its fix: not PEM, an encrypted key, a key
  that does not match the certificate. The start-up warnings for an expired certificate, one that
  expires within 14 days and one not for the bind address.
- [x] `crates/nvs-server/src/serve.rs:3407`: a rejected head that starts with `0x16 0x03` logs the
  proxy warning, at most one line a minute, with the count of lines not written.
- [x] Rust tests, each named with `tls_on_the_wrong_port`: plain HTTP to the viewer's TLS port gets the
  `400` text, a TLS handshake to the plain listener gets the `400` and one log line, and a second one
  within the minute adds no line. Rust tests for the certificate warnings in `secure.rs`. The check
  `inbound` runs the first group.

### 6. the feature proofs of every feature the messages reached

**Split:** one writing subagent per class `bun nv proofs --owed --goal tls-failure-messages` names,
side by side, and none of them builds. Each gets § *Text an end user reads* in AGENTS.md and the
member's current proofs. The session builds and runs `bun nv proofs --comments` over every new or
changed `.nvs` once they all end.

- [x] `tests/hostile/core/Http/Client/` gains an attack: a server that answers with another key than
  the pinned one. The call fails, and the message gives the presented hash and says to confirm it
  with the server's operator.
  - [x] `tests/hostile/core/Http-Client/get/02-a-server-with-another-key-than-the-pin.nvs` and its
    `nvs.toml` (`[capabilities.tls] pin`), `requires: redis`, against port 16380.
  - [x] it compiles, passes `proofs --comments`, and ran green once against `openssl s_server`.
- [x] Each `about.md` of a client whose failure messages changed says in one sentence that a failed
  TLS connection names its fix, and links to the website page from stage 7.
  - [x] `Http-Client/request`, `Mail/send`, `Imap/open`, `FileTransfer/open`, `Ldap/open`,
    `Db/open`, `config/cache-shared` and `config/tls-client`, each under 200 words.
- [x] `bun nv proofs --owed --goal tls-failure-messages` names nothing, and the check `proofs` is
  green. Each feature it names is paid here, new or changed, listed above or not.
  - [x] `--owed` named only `perf`, for 33 `Core\Http` features; all recorded (`1377d7852f`).
  - [x] the `reviewed` proofs of the eight changed `about.md` move to stage 8's review, which
    already owns them (standing decision, stage 6).

### 7. the help, the reference and a website page say what each TLS failure means

- [x] `website/src/content/docs/guides/how-to-use/tls-connections.mdx:1`: a page for a reader who has
  a TLS error in front of them. One section per cause, in the order a reader meets them: the message
  they see, what it means, who can fix it, and the fix. Its entry in the sidebar in
  `website/astro.config.ts`.
- [x] `website/src/content/docs/guides/how-to-use/sending-mail.mdx` and `transferring-files.mdx` link
  to the new page where they talk about TLS, and are reread and stamped (`bun nv site --stamp`).
- [x] `docs/reference/tools/20-config.md`: `[tls.client]` and `[debug] tls_cert_file` link to the page.
- [x] `website/src/data/changes.json`: one `changed` entry, "a failed TLS connection names its cause,
  who can fix it and how", with the features `bun nv proofs --owed` named in stage 6. One `changed`
  entry for `nvs debug` (the plain-HTTP answer and the certificate warnings), and one for the plain
  listener's log line.
- [x] `bun nv site --check stale` and `changes` are green.

### 8. the goal is verified once, and every failure is fixed

- [ ] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over the new page,
  every `about.md` this goal changed and every message in stage 3's and stage 4's tests, and
  `bun nv site --check review` is green.
  - [x] stage 6's reader read the eight `about.md`; its summaries matched each feature.
  - [ ] fix its findings, all in older sentences, trimming as you add (each file is at 180 to 197
    of 200 words): `request`'s "sent again" and `retryIdempotencyKey`; `Mail/send`'s "header
    line", "bounce", "Message-ID"; IMAP undefined in `Imap/open`; `FileTransfer/open`'s
    three-condition `RuntimeError` sentence, and sftp/ftps/ftp; LDAP undefined and the two-idea
    `Tls::None` sentence in `Ldap/open`; `Db/open`'s "turns that off" and `:memory:`;
    `cache-shared`'s which-option-needs-which-grant; `tls-client`'s `keylog` "session keys".
  - [ ] review the new page and the messages, then stamp every text.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 7 are done, stage 7 in one session. The page is
`website/src/content/docs/guides/how-to-use/tls-connections.mdx`, in the sidebar after
*Transferring files*. `sending-mail.mdx`, `transferring-files.mdx` and both rows of
`docs/reference/tools/20-config.md` link to it. `changes.json` has three new `changed` entries at
its top. `site --check stale` and `changes` are green, with 15 reread texts stamped. The rule's model
message now reads as `tls_fix` words it. `proofs --owed` names `reviewed` alone, for ten features:
the nine of the `changed` entry and `tools:config/the-blocks-the-binary-accepts`, which the
reference edit reached. Stage 8's review pays them. The nightly's seven failures came from run
`289e54aca1`, 193 commits behind; the outlook-messages full gate went green after it.

Tests that may go red at the gate, because they pin text stages 3 and 4 changed and were not run:
any other test that matches "TLS handshake", "did not complete" or "the last one said" for an LDAP
block, in `crates/nvs-stdlib/src/ldap/` and `crates/nvs-cli/tests/client_relax.rs`; any test that
reads "offers no `STARTTLS`", "refused `AUTH TLS`" or a MySQL capability list in `{:?}` form,
including `crates/nvs-ldap/tests/samba.rs` and the compose tests under `tests/db/`; any test of an
LDAP block whose StartTLS fails, which now walks to the next URL; and any `.nvst` case that prints a
TLS failure.

### Next

Stage 8 from its first item: the newcomer review (`docs/agent/prose.md` § *A newcomer reads it*).
First fix the reader's findings stage 6 listed under the item, then `bun nv site --review` for the
batch: the new page, the ten features' texts and the messages in `tls_fix.rs` `explain`. Stamp with
`bun nv site --review --stamp`. Then `bun nv close --goal tls-failure-messages` and the goal's own
tests by name; this goal is not the chain's full gate unless the pack says so. Do not edit
`crates/nvs-stdlib/src/http.rs` or `http/socket.rs`, or the perf figures go stale again.

### Backlog

- A client certificate for the blocks that have none today (`[mail.<name>]`, `[imap.<name>]`,
  `[db.<name>]`, `[ldap.<name>]`, `[file_transfer.<name>]`, the shared cache). Only `Core\Http\Client`
  takes `identity`. This is a feature, and its own goal.
- A `reason` a program can read on the thrown error, so code can tell an expired certificate from a
  wrong name without reading the message. A `Core` API change, and its own goal.
