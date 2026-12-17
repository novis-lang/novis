A developer's local viewer reaches a server's debug service over TLS 1.3 with mutual authentication.
The developer presents a key the server's `[debug.remote] keys` lists, and the viewer checks the
server against the fingerprint the project pins or against the certificate of its domain. A
connection without a listed key ends in the handshake, before any HTTP byte is read. The page talks
only to the developer's local service, so the browser's one sign-in to it covers every server it
reaches (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).

**Each server keeps its own records, and the developer's service is a client.** The server's `nvs
debug` holds its index under its own `index_age` and `index_max`, as every service does
(`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`). The developer's
local `nvs debug` connects to the server's API and serves what it reads to the browser under the same
API shapes, so every view works on a remote server with no change but a server selector
(`rule:testing/the-project-lists-its-debug-servers`). Production data stays on the server and never
fills a laptop. The private key never reaches the browser, and the page's policy of no other origin
stays (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).

**A developer's key is one Ed25519 key pair per person.** `nvs debug key` makes it once in the
developer's own Novis folder, outside every project and private to their account, and prints the
public half as `ed25519:<base64>`. `nvs` keeps no other folder per user, so the folder is the
platform's configuration folder: `%APPDATA%\nvs`, `~/Library/Application Support/nvs` and
`$XDG_CONFIG_HOME/nvs`, `~/.config/nvs` where that is unset. A second run prints the same public key
and makes nothing.

**The client presents a self-signed certificate around that key.** `rcgen` makes it, and a custom
`rustls` client verifier accepts it when its public key equals one in `[debug.remote] keys`. The
verifier ignores every other field of the certificate: its names, its dates and its issuer say
nothing a listed key does not. The TLS 1.3 `CertificateVerify` signature proves the client holds the
private half, and it covers that one handshake, so a captured handshake cannot be replayed.

**No HTTP byte is read before the key is checked.** The verifier runs inside the handshake, and
`hyper` starts only on a connection whose handshake ended. On a public port, the code an attacker
without a listed key reaches is the `rustls` handshake alone. Every refusal of a presented
certificate ends with the same alert, `handshake_failure`, whatever its cause: another key, another
algorithm or a bad signature. A client that presents no certificate gets `certificate_required`,
which TLS 1.3 requires, and which tells it only what it already knows. So a scan learns nothing about
which check failed. Plain HTTP gets no answer. The server
still writes one line naming the client's address and the cause, at most one a minute
(`rule:security/a-failed-tls-connection-names-its-fix`).

**No token and no cookie on a remote connection.** The key is the identity. Each request carries its
key's name from the handshake to the handler, and every audit record names it. The client is a
developer's own `nvs debug` and never a browser, so a request that sends an `Origin` is refused, and
only the reading routes under `/api/` answer. The viewer's own settings file is the developer's,
and is not reached from another machine. A route that changes the server is added with the capture
that needs it.

**The service reloads its keys itself.** It is a process of its own and is not reached by the
server's reload, so it takes the stamps of the files its configuration was read from, as the server's
configuration check does, and reads the keys again when one moved and held. A removed key's open
connections are shut at once, and a key removed during a handshake is not admitted.

**The server is checked against the fingerprint its entry pins.** A `[[debug.server]]` entry's
`fingerprint` is `sha256:` and the SHA-256 of the server certificate's public key, so a certificate
renewed with the same key keeps its pin. An entry without one is checked by the web's certificate
authorities against its host name (`rule:security/one-tls-client`'s roots). A mismatch never
connects, and its error names the entry's line in `nvs.toml` to change. There is no "trust it the
first time". A forged server certificate gains an attacker nothing but showing the developer fake
data, because the client's signature covers that one handshake and cannot be relayed to the real
server. `nvs debug fingerprint`, run on the server, prints the `fingerprint = "sha256:..."` line,
and the server writes the same line at start, for a host where nobody has a shell. It is one
`Info` record to `[log] target` and to the viewer's server lines, never standard error alone, since
a service loses that. The record's `fingerprint` field is the bare `sha256:` value, so a JSON log
is searched by the field.

**Nothing on the listener names Novis, and it has no default port.** `[debug.remote] listen` is an
address the operator picks. A `[debug.remote]` block without it stops the start, and the error says
so. The operator writes the port in the
firewall and in `[[debug.server]]` anyway, so a default saves nothing, and it would give every scan of
the internet one port to try on every Novis server. A port alone is not the protection, because a
scan of all ports of one host takes minutes: the protection is that nothing past the handshake
answers without a listed key. The server's certificate carries its host names alone, with an empty
subject. `rcgen::generate_simple_self_signed` writes the subject `rcgen self signed cert`, which a
scanner can search for, so the remote certificate and the local viewer's certificate off loopback
both set an empty subject.

**A host that exposes only 443 shares it at its proxy, by ALPN.** The application server ends no
TLS (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`), so the port a browser reaches
belongs to the proxy in front of it. The developer's client offers the ALPN protocol `nvs-debug/1`,
and a proxy that reads the ClientHello without ending TLS (nginx's `ssl_preread`, HAProxy's
`req.ssl_alpn`) sends that connection to `listen` and every other one on as before. The handshake
still runs between the developer's client and the remote listener, so the key, the pin and the
single alert are unchanged, and no Novis process parses a byte of the application's traffic to
route it. The listener sets no ALPN protocol and ignores the offer: answering it would give a
scanner that offers `h2` a second alert, `no_application_protocol`. A load balancer that ends TLS
itself cannot route it, and an SSH tunnel to `listen` is the way there. `listen = "app"` is refused
like any value that is not an address, and its help names this route.

**Every connection is logged.** A connection, a refused handshake that named a key, and an end each
write a `Log` record with source `remote` and the key's name, on the server, so they are in the
server's index under its window (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`).

**The keys are reloadable.** `[debug.remote]` is `Reloadable`
(`rule:config/reloadability-is-its-own-field`), and a reload that removes a key ends that key's open
connections and every capture it armed (`rule:testing/a-capture-is-armed-for-a-window`).

- **Memory:** a server with no `[debug.remote]` holds nothing. A server with it holds the service
  process, its parsed key list, and one thread per remote connection inside the listener's bound of
  64. The developer's service holds one TLS connection per open server.

**Declined:**
- **A relay service between a server and a developer.** It is new infrastructure to run, and it would
  be a party that sees the traffic.
- **A server pushing its records to a developer's machine.** Production data would spread onto
  laptops, outside the window the server enforces.
- **The local viewer's shared token and cookie for a remote server.** They give no identity per
  person, and the HTTP parser is reached before the check.
- **Raw public keys (RFC 7250).** They negotiate the server's certificate type in the same exchange,
  and a server with a real certificate for its domain must keep presenting it.
- **Trust on first use.** The first connection is the one an attacker on the path controls, and a
  pin a developer copies from the server's own output costs one line.
- **A default remote port.** Above.
- **`listen = "app"`, the debug service on the application's own TLS port.** The application server
  has no TLS listener, by `rule:http-server/two-deployments-and-nothing-a-proxy-owns`, and adding
  one for this would bring certificate loading, SNI and ALPN onto the request path. A Novis router
  in front of 443 would add a hop to every request. The proxy that already owns 443 routes by ALPN
  for nothing.
