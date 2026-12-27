The SSH client is written in Rust in its own crate, `nvs-ssh`, with no C and no async runtime. It is
sans-I/O: it turns bytes in into bytes out and events, and `nvs-stdlib` drives it over the runtime's
TCP stream, as `imap-codec` is driven, so every wait is the reactor's park and there is no second event
loop (`rule:concurrency/one-scheduler`). It opens the `sftp` subsystem and nothing else, for
`rule:core-classes/file-transfer`. The crate keeps the workspace's `unsafe_code = "forbid"`.

**Every primitive but one comes from `ring` 0.17**, which rustls already links: X25519 and
P-256/P-384 ECDH, `chacha20-poly1305@openssh.com`, AES-GCM, SHA-256/512 and HMAC, and verification
and signing for Ed25519, ECDSA P-256/P-384 and RSA with SHA-256/512. The one other is ML-KEM-768,
the post-quantum half of the hybrid key exchange, from `libcrux-ml-kem`, which the TLS group already
links (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`). **Keys are parsed with the
`ssh-key` crate**, parsing only, with its `encryption` feature for passphrase-protected OpenSSH keys (bcrypt-pbkdf); every
signature is made and checked by `ring`. `ssh-key` 0.6 with `std`, `ecdsa` and `encryption` passes
`deny.toml`. It is on the `digest 0.10` generation of RustCrypto, beside the tree's 0.11, so it brings
older copies of `sha2`, `aes` and their siblings; the crate moves to `ssh-key` 0.7 once a release that
is not a release candidate exists, and the copies leave with it.

**What is offered, in this order.** Key exchange: `mlkem768x25519-sha256`, `curve25519-sha256`,
`curve25519-sha256@libssh.org`, `ecdh-sha2-nistp256`, `ecdh-sha2-nistp384`. Host keys: `ssh-ed25519`, `ecdsa-sha2-nistp256`,
`ecdsa-sha2-nistp384`, `rsa-sha2-512`, `rsa-sha2-256`. Ciphers: `chacha20-poly1305@openssh.com`,
`aes256-gcm@openssh.com`, `aes128-gcm@openssh.com`. No MAC is negotiated, since every cipher is an
AEAD. The MAC lists still name `hmac-sha2-256-etm@openssh.com` and `hmac-sha2-256`, which are never
used, because some servers refuse a `KEXINIT` with no MAC name they know. Compression: `none`. This
covers OpenSSH 6.5 and later, AWS Transfer Family, Azure Blob SFTP and Windows' OpenSSH server.

**The host key is verified on every connection**, against the block's `host_key` fingerprints or its
`known_hosts_file`, before sign-in. A key that matches neither, or matches an `@revoked` line, ends the
connection, and the check runs before the server's signature is checked and before any key is derived.
When `known_hosts_file` names keys, the host-key algorithms of their types are offered first, as
OpenSSH orders them, so a server with several keys presents a known one. A `SHA256:` fingerprint does
not say its key type, so with `host_key` the order is the list above, and the key to pin is the one the
server presents for it.

**A scan reads a host key and trusts none** (`Transport::scan`). It offers one host-key algorithm, checks
that the server's signature over the exchange hash is made by the key presented, keeps that key and
sends `SSH_MSG_DISCONNECT` before any key is derived, so it can never sign in. A server without the
algorithm fails the key exchange. `nvs config host-key` runs one scan per key type.

**Strict key exchange is always offered** (`kex-strict-c-v00@openssh.com`), which closes the Terrapin
prefix-truncation attack. When the server does not offer it, ChaCha20-Poly1305 is not used, and an
AES-GCM cipher is, which Terrapin does not affect. To know which, **the client reads the server's
`KEXINIT` before it sends its own**, and leaves ChaCha20-Poly1305 out of its list when the server's has
no `kex-strict-s-v00@openssh.com`. That costs no round trip, since the client cannot send its
key-exchange value before it knows the server's list. A server that waits for the client's `KEXINIT`
first would wait until the block's `timeout`; OpenSSH, Go's `x/crypto/ssh`, libssh and Paramiko all
send theirs at once. Under strict key exchange the server's `KEXINIT` must be its first packet, no
other message may arrive during the first key exchange, and each sequence number restarts at zero
after each `NEWKEYS`.

**Rekeying** happens after 1 GiB in either direction or one hour, as OpenSSH does, and whenever the
server asks. A message sent during a key exchange waits in a queue and goes out under the new keys.

**Padding.** A clear packet is padded so its length field, padding length, payload and padding are a
whole number of 8-byte blocks. Under an AEAD the length field is additional data outside the
encrypted blocks, so it is left out of the count, as OpenSSH's `packet.c` leaves it out: the rest is
a whole number of 8-byte blocks under ChaCha20-Poly1305 and of 16-byte blocks under AES-GCM. A packet
read that breaks this ends the connection.

**Bounds.** A packet longer than 256 KiB, OpenSSH's own maximum, is refused when its first four bytes
are read, before a buffer is made for it. At most 64 KiB is read before the server's version line, as
`Core\Imap`'s greeting cap is, and the version line is at most 255 bytes (RFC 4253 § 4.2). At most 256
replies to the server's own requests wait for one key exchange to end (`MAX_WAITING_REPLIES`), and one
more ends the connection: a server that never sends its `KEXINIT` could otherwise add a reply per
request until the call's `timeout`. What the client itself sends is not counted there, because the
layer above bounds it. An SFTP handle longer than 256 bytes, the protocol's own maximum, ends the
session (`MAX_HANDLE`): each of the 64 requests in flight carries the handle. The server chooses the
order of its replies, so the ones that arrive before the awaited one are kept, and each read of the
socket asks the request's memory limit first.

**Sign-in** tries what the block holds in the order `publickey`, then `password`, then
`keyboard-interactive`, which answers each prompt with the password, since many servers offer only
that. The first method the block holds is sent at once, with no `none` request to learn the
server's list, which saves a round trip per connection; a refusal names the methods the server
accepts, and the next one in the same order that it names is tried. Each method is tried once, so a
wrong password is sent once. A `publickey` request is signed at once, with no `PK_OK` query first,
since there is one key. A banner from the server is read and discarded, and a request for a new
password ends the sign-in. At most three `keyboard-interactive` rounds of at most 16 prompts are
answered.

**An RSA key signs with SHA-2 only.** The client offers `ext-info-c` in its first `KEXINIT` and
reads the server's `EXT_INFO` (RFC 8308). It signs with the first of `rsa-sha2-512` and
`rsa-sha2-256` that `server-sig-algs` names, skips `publickey` when it names neither, and uses
`rsa-sha2-512` when the server sends no `server-sig-algs`.

**Key files.** An OpenSSH key, encrypted with its passphrase or not, is parsed by `ssh-key`, and its
numbers go into a `ring` key pair. An OpenSSH RSA key has no `d mod (p-1)` and `d mod (q-1)`, which
`ring` needs, so `nvs-ssh` computes them once when the key loads, in steps that depend only on the
key's size. An unencrypted PKCS#8 key is read by `ring` directly. An encrypted PKCS#8 key is not
read: its PBES2 envelope needs the `pkcs5` crate family for a format `ssh-keygen -p` converts, and
the block's boot check says so. A passphrase beside a key that is not encrypted is an error, since
it would never be used. Ed25519, ECDSA P-256 and P-384, and RSA keys of 2048 to 4096 bits sign; a
P-521 key is refused, since `ring` has no P-521.

**One channel.** After the sign-in, the client opens one `session` channel and asks for the `sftp`
subsystem on it, and nothing else. A channel the server opens is refused as administratively
prohibited, and a global or channel request that wants a reply is answered with a failure. The
client grants a 2 MiB window and takes packets of 32 KiB, as OpenSSH's session channel does, so 64
SFTP reads of 32 KiB fit in flight. Data past the window ends the connection. The window is granted
again once half of it is taken by the layer above, so received data waiting to be taken is at most
2 MiB. Data to send waits while the server's window is closed, and goes out in pieces of at most
the server's packet size and 64 KiB.

**SFTP is protocol version 3** (draft-ietf-secsh-filexfer-02), the version OpenSSH and every hosted
service speak, with the `posix-rename@openssh.com` and `fsync@openssh.com` extensions where offered.

**Tests.** A test-only server role behind the crate feature `test-server` runs key exchange from the
server's side, the three sign-ins and an SFTP server over a temporary folder, so every SSH and SFTP
test runs on every CI runner. The test server shares the client's packet code, so it cannot catch a
mistake both sides make. Interop against a real OpenSSH `sshd` runs on Linux
(`crates/nvs-cli/tests/file_transfer_interop.rs`): one case under ChaCha20-Poly1305 with a pinned
Ed25519 host key and an Ed25519 key, one under AES-GCM with an RSA host key from a `known_hosts` file
and an encrypted ECDSA key.

What it spends: per connection, the bytes read and not yet a whole packet (at most one packet of
256 KiB), the bytes not yet sent, the cipher and key-exchange state, the messages queued during a
key exchange, the one `ring` key pair a `publickey` sign-in holds, at most 2 MiB of channel data
received and not yet taken, and the channel data sent and waiting for the server's window, which
the layer above bounds. All of it is freed when the connection closes.

**Declined:**
- **`russh`.** It needs a tokio runtime, which `rule:concurrency/one-scheduler` declines, as `sqlx` is.
- **`ssh2`.** It binds libssh2, a C library with its own memory-safety advisories, and needs a raw
  socket the reactor does not own.
- **The `rsa` crate.** It carries RUSTSEC-2023-0071, a timing side channel in its private-key
  operations; `ring` signs instead.
- **Encrypted PKCS#8 keys.** They need `pkcs5`, scrypt and AES-CBC beside `ssh-key`'s own
  ciphers, and `ssh-keygen -p -f <file>` rewrites one as an encrypted OpenSSH key.
- **A `none` request and a `PK_OK` query before signing in.** Each costs a round trip per
  connection and decides nothing a refusal does not also say.
- **Compression, the CBC and CTR ciphers, `hmac-sha1`, `ssh-rsa` (SHA-1) signatures, `ssh-dss` and the
  Diffie-Hellman groups.** Each is weak or needs primitives `ring` does not expose.
- **`sntrup761x25519-sha512`.** Every server that offers it also offers `mlkem768x25519-sha256`, and
  Streamlined NTRU Prime is not a NIST standard.
- **`exec`, a shell, port forwarding, agent forwarding and SCP.** `Core\Process` runs a real `ssh`.
