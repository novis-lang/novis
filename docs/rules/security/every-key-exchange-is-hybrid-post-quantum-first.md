Every TLS session Novis opens, as a client or as a server, offers the hybrid post-quantum key
exchange **X25519MLKEM768** first. It joins ML-KEM-768 (FIPS 203) and X25519, and the session key
stays secret while either one holds. The threat it answers is the recording one: traffic captured
today and decrypted once a quantum computer can break X25519. Signatures are not part of it: a forged
signature needs the quantum computer during the handshake, so certificates stay as they are.

**What a session offers, in order.** `nvs_host::tls::provider()` is the one `rustls` provider every
client and server config in the shipped binary is built over: `NvsTls`'s configs, the debug viewer's
server and its remote client. Its key exchange groups are X25519MLKEM768, X25519, P-256 and P-384.
Everything else is `ring`'s default provider.

- **A client sends two key shares**: the hybrid share (1216 bytes) and a plain X25519 share from the
  same X25519 key. A server that does not know the hybrid picks X25519 at once, with no
  HelloRetryRequest and no second key generation.
- **A server picks the hybrid** whenever the client offers it, and encapsulates to the client's key.
- **TLS 1.2 never offers it.** The group is defined for TLS 1.3 alone, so a session at the 1.2 floor
  offers X25519 first.
- **There is no setting to turn it off.** The one known failure is a middlebox that drops a large
  ClientHello, and the plain X25519 share does not help there. A real report of one opens a new goal.

**The construction** is `draft-ietf-tls-ecdhe-mlkem`'s, code point 0x11EC, with ML-KEM first: the
client's share is the encapsulation key then the X25519 key, the server's is the ciphertext then its
X25519 key, and the shared secret is the ML-KEM secret then the X25519 secret. It lives in
`crates/nvs-host/src/tls/hybrid.rs`. ML-KEM-768 is `libcrux-ml-kem`, formally verified, pure Rust,
and every random byte it takes comes from `ring`'s `SystemRandom`. The workspace `Cargo.toml` row
says why that crate.

**Every SSH connection offers `mlkem768x25519-sha256` first**, then the elliptic-curve exchanges
`rule:core-classes/ssh-client` lists. It follows `draft-ietf-sshm-mlkem-hybrid-kex` and travels in
messages 30 and 31, as the ECDH exchanges do. The client's `C_INIT` is the encapsulation key then
its X25519 key, and the server's `S_REPLY` is the ciphertext then its X25519 key. The shared secret
`K` is SHA-256 over the ML-KEM secret then the X25519 secret, and it enters the exchange hash and the
key derivation as a `string`, where the ECDH exchanges use an `mpint`. `crates/nvs-ssh/src/kex.rs`
is the construction, and a value of the wrong length ends the connection. A server without the
hybrid agrees on `curve25519-sha256` from the same `KEXINIT`, with no extra round trip.

**What it spends**, per `rule:programs/memory-priority`. Latency: about 1.2 KB more in each
ClientHello and 1.1 KB more in the server's reply, and one ML-KEM key generation and decapsulation
per handshake, tens of microseconds, with no extra round trip. Memory: the 2400-byte decapsulation
key, held from the ClientHello to the ServerHello, per handshake in flight. Nothing is kept per
request. SSH spends the same per key exchange, rekeys included, and holds the decapsulation key
from `C_INIT` to the server's reply. Simplicity: one module per protocol and no setting.

**Proof.** `crates/nvs-host/tests/tls_hybrid.rs` runs both ends in memory and reads the ClientHello's
groups and key shares. `crates/nvs-host/tests/tls_interop.rs` negotiates the group with OpenSSL 3.5's
`s_server` and `s_client`. `crates/nvs-ssh/tests/ssh_transport.rs` runs every SSH key exchange
against the in-process server and refuses a hybrid value of the wrong length, and
`crates/nvs-ssh/tests/ssh_interop.rs` agrees on the hybrid with OpenSSH's `sshd`. CI's Linux
x86_64 job runs both interop files with `NVS_INTEROP` set. The Linux aarch64 runner's image ships
OpenSSL 3.0 and OpenSSH 9.6, so there both files print why they did not run.

**Declined:**
- **Switching `rustls` to `aws-lc-rs`**, which ships ML-KEM. It brings back the C and `cmake`
  dependency the `ring` choice refused, for one primitive.
- **A setting that turns the hybrid off.** It would be a second behaviour on every platform, for a
  failure nobody has reported.
- **`SecP256r1MLKEM768` or ML-KEM-1024 as well.** X25519MLKEM768 is the group browsers and servers
  deploy, and every peer that speaks a hybrid speaks this one.
- **`sntrup761x25519-sha512` for SSH.** Every server that offers it offers the ML-KEM hybrid too, and
  Streamlined NTRU Prime is not a NIST standard.
- **ML-DSA host keys for SSH.** No SSH standard defines one yet.
