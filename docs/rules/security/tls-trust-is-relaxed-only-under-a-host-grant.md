Certificate verification on an outbound TLS connection is strict by default and is relaxed only when two
independent things agree: a `[capabilities.tls]` grant names the host, and the connection itself asks.
This holds for **every outbound TLS client, the same way**: `Core\Http\Client`; `Core\Db::open` and
each `[db.<name>]` block over PostgreSQL, MySQL, MariaDB and SQL Server; `Core\Ldap::open` and each
`[ldap.<name>]` block; each `[mail.<name>]` relay; each `[imap.<name>]` block; and the shared cache's
`[cache.shared]` over `rediss://`. Four relaxations, four grants, and one name for each on each side:

| Program option | Block key | Grant | Does |
|---|---|---|---|
| `tlsCa: string` | `tls_ca_file` (no grant) | `tls.anchors` | trusts exactly the PEM certificates given, for this connection, in place of `[tls.client] roots` |
| `tlsPin: string\|array<string>` | `tls_pin` (a string or a list) | `tls.pin` | accepts a peer whose SubjectPublicKeyInfo hashes to one of the `sha256//<base64>` values, with no chain |
| `tlsVerifyHost: false` | `tls_verify_host = false` | `tls.any_name` | builds and checks the chain, and skips only the name |
| `tlsVerify: false` | `tls_verify = false` | `tls.insecure` | checks neither |

A program option is a field of the call's or the open's settings: `Core\Http\Client`'s request
options, `Core\Db::open`'s and `Core\Ldap::open`'s settings. A block key is the operator's, in the
block that names the endpoint. A block's `tls_ca_file` is the one key with no grant, because it is the
operator's own file, resolved and trust-checked at boot (`rule:security/the-client-trust-roots-are-the-operators`),
and it only ever replaces one trust set with another. `tls_verify = true` and `tls_verify_host = true`
are accepted and change nothing.

**No grant has a `true` spelling.** Each is a list of hosts, matched as `net.connect` matches them, for
`net.internal`'s reason: what a deployment relaxed stays legible host by host in review, where a boolean
is one line nobody reads again. The grant and the relaxation are both owed, and a grant changes nothing
about a connection that does not ask. Two halves because each answers a different party's question: the
deployment says *where* this may happen, the code or the block says *here*.

**Each side is checked at the earliest point it can be.** A program option whose host the grant does
not list throws a `LogicError` naming the grant, before a connection is made, asked of the request's own
configuration snapshot per `rule:security/capability-question-is-grant-and-scope`. A call that follows
redirects carries its options to each hop, so each grant is asked again for the host of that hop, and one
that does not list it throws a `RuntimeError` before the hop connects. A block key whose
host the grant does not list fails the boot, and a reload, naming the key and the grant: the block and
the grant are both static configuration, so nothing waits for the first connection to find it.

A relaxed session still checks the handshake signature against the key the peer presented, so the peer
does hold that key; what is skipped is only the question of whose key it is. The verifiers plug into
`rustls`'s custom-verifier seam inside `nvs_host::tls`, so `rule:security/one-tls-client` still holds and
a client still cannot hand in a session — it hands in a policy value the module builds one from, through
the one door every client uses. **That policy is part of every client pool's key**: the HTTP pool
(`rule:http-server/an-outbound-connection-is-pooled-per-core-and-stays-pinned`), the database pool, and
the LDAP, mail and Redis pools. A connection opened under `tls_verify = false` never serves one that
verifies. IMAP pools no session, so it has no key to split: each `[imap.<name>]` open is a new session
under its block's own policy.

A relaxation is always an encrypted session. Plaintext stays where each client's own rule puts it:
`rule:core-classes/db-safe-connection-defaults` refuses it for a database off loopback, LDAP keeps its
cleartext grant and mail its `tls = "none"`. `Core\Ldap::Tls` picks LDAP's transport (`required`,
`starttls`, `none`), not its trust, and is not a relaxation. A relay's relaxation does not reach the
OAuth token endpoint it fetches a token from: that is another host, and it keeps verifying with the
block's `tls_ca_file`.

`tlsMinimumVersion: "1.3"` and `tls_min_version = "1.3"` need no grant, because they can only tighten, and
a value under `[tls.client] min_version` throws a `LogicError` at the call, and fails the boot in a
block, rather than being raised silently. And the boot prints every relaxed grant, every start, one
line per grant and host: a weakening nobody is reminded of outlives the incident it was added for.

**What `tls_verify = false` costs on a database is said where a user reads it.** SQL Server's login
sends the password inside TLS under a reversible scramble, so an unverified session gives it to a
man-in-the-middle. PostgreSQL's SCRAM keeps the password, but every query and row is readable. The
reference and the feature's `about.md` say so, and recommend a real certificate with `tls_ca_file`.

**What it spends:** one policy value per pool key, a few words, and a pool of its own per distinct
relaxation in use. A deployment that relaxes nothing pays nothing.

**Declined:**
- **A database-only spelling of trust, such as an enum of `sslmode` values on `Core\Db::open`.** Two
  ways to write one relaxation drift apart, and one of them ends up weaker than its name says.
- **A relaxation key with no grant behind it, for the operator's own blocks.** The block and the
  program are written by different hands as often as not, and a grant is the one line a security
  review reads for every client at once.
