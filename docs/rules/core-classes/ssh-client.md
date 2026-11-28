The SSH client is written in Rust in its own crate, `nvs-ssh`, with no C and no async runtime. It is
sans-I/O: it turns bytes in into bytes out and events, and `nvs-stdlib` drives it over the runtime's
TCP stream, as `imap-codec` is driven, so every wait is the reactor's park and there is no second event
loop (`rule:concurrency/one-scheduler`). It opens the `sftp` subsystem and nothing else, for
`rule:core-classes/file-transfer`. The crate keeps the workspace's `unsafe_code = "forbid"`.

**Every primitive comes from `ring` 0.17**, which rustls already links: X25519 and P-256/P-384 ECDH,
`chacha20-poly1305@openssh.com`, AES-GCM, SHA-256/512 and HMAC, and verification and signing for
Ed25519, ECDSA P-256/P-384 and RSA with SHA-256/512. **Keys are parsed with the `ssh-key` crate**,
parsing only, with its `encryption` feature for passphrase-protected OpenSSH keys (bcrypt-pbkdf); every
signature is made and checked by `ring`. If `ssh-key` or a feature of it fails `deny.toml`, the key
formats are parsed by hand in `nvs-ssh`.

**What is offered, in this order.** Key exchange: `curve25519-sha256`, `curve25519-sha256@libssh.org`,
`ecdh-sha2-nistp256`, `ecdh-sha2-nistp384`. Host keys: `ssh-ed25519`, `ecdsa-sha2-nistp256`,
`ecdsa-sha2-nistp384`, `rsa-sha2-512`, `rsa-sha2-256`. Ciphers: `chacha20-poly1305@openssh.com`,
`aes256-gcm@openssh.com`, `aes128-gcm@openssh.com`. No MAC is negotiated, since every cipher is an
AEAD. Compression: `none`. This covers OpenSSH 6.5 and later, AWS Transfer Family, Azure Blob SFTP and
Windows' OpenSSH server.

**The host key is verified on every connection**, against the block's `host_key` fingerprints or its
`known_hosts_file`, before sign-in. A key that matches neither ends the connection.

**Strict key exchange is always offered** (`kex-strict-c-v00@openssh.com`), which closes the Terrapin
prefix-truncation attack. When the server does not offer it, ChaCha20-Poly1305 is not used, and an
AES-GCM cipher is, which Terrapin does not affect.

**Rekeying** happens after 1 GiB in either direction or one hour, as OpenSSH does, and whenever the
server asks.

**Sign-in** tries what the block holds, in the server's order of `publickey`, then `password`, then
`keyboard-interactive`, which answers each prompt with the password, since many servers offer only
that. A banner from the server is read and discarded.

**SFTP is protocol version 3** (draft-ietf-secsh-filexfer-02), the version OpenSSH and every hosted
service speak, with the `posix-rename@openssh.com` and `fsync@openssh.com` extensions where offered.

**Tests.** A test-only server role behind the crate feature `test-server` runs key exchange from the
server's side, the three sign-ins and an SFTP server over a temporary folder, so every SSH and SFTP
test runs on every CI runner. Interop against a real OpenSSH `sshd` runs on Linux.

What it spends: per connection, two packet buffers of 256 KiB and the cipher and key-exchange state,
freed when the connection closes.

**Declined:**
- **`russh`.** It needs a tokio runtime, which `rule:concurrency/one-scheduler` declines, as `sqlx` is.
- **`ssh2`.** It binds libssh2, a C library with its own memory-safety advisories, and needs a raw
  socket the reactor does not own.
- **The `rsa` crate.** It carries RUSTSEC-2023-0071, a timing side channel in its private-key
  operations; `ring` signs instead.
- **Compression, the CBC and CTR ciphers, `hmac-sha1`, `ssh-rsa` (SHA-1) signatures, `ssh-dss` and the
  Diffie-Hellman groups.** Each is weak or needs primitives `ring` does not expose.
- **`mlkem768x25519-sha256` and `sntrup761x25519-sha512`.** `ring` has no ML-KEM, and every server that
  offers them also offers `curve25519-sha256`. When the dependency gains ML-KEM, it goes first in the
  list and no block changes.
- **`exec`, a shell, port forwarding, agent forwarding and SCP.** `Core\Process` runs a real `ssh`.
