There is one TLS client in the tree, with one answer to "whose certificates do you believe" and one
door into it: `NvsTls::over_policy`, which takes a connected transport and a policy value. Every client
uses that door — HTTP, the database drivers, LDAP, SMTP, IMAP and Redis — and there is no other
constructor, so no client can skip the policy. A driver that needs a handshake tunnelled inside its own
framing reaches the same door over a **generic transport** — an ordinary read/write adapter — rather
than building a second session of its own.

A second TLS session inside a driver crate would be a second answer to a question already decided at
length, and the failure mode is not a compile error: it is one client verifying peers strictly and
another not. Verification is strict by default, and relaxed only where a `capabilities.tls` grant names
the host and the connection asks for it (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
The policy value carries everything a connection may change about trust: a block's anchor bundle, the
call's own anchors, its pins, the two verification switches and the version floor. The default policy
verifies against `[tls.client] roots`. A client with nothing to relax passes the default, so the one
door is also the strict one. The plaintext phase of a connection is only ever the upgrade request itself.

What does not generalise is what belongs to the socket rather than to the session — the deadline and
the peer address — so there is still one clock, on the thing that waits.

The client's transport defaults to the plain TCP stream, so the bare type name the HTTP and mail
clients use keeps its meaning with no second name to keep in step. Two shapes reach it: an in-band
upgrade over the same socket (PostgreSQL's `SSLRequest`, MySQL and MariaDB's `CLIENT_SSL` flag, SMTP's
and IMAP's `STARTTLS`), and SQL Server's handshake tunnelled inside TDS `PRELOGIN` packets, where the
bytes the session produces are not the bytes on the socket.

**Declined:**
- **A second `rustls` session inside the database crate for TDS.** Two answers to the trust-anchor
  question, one of which nobody would remember to update.
- **A constructor per need beside the policy one, such as a bundle-only door.** A client that took the
  narrower door could not be relaxed, and could not be audited by reading one call either.
