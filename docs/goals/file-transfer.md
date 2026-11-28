---
looper: 1
title: "a program reads and writes files on FTP, FTPS and SFTP servers"
summary: "Reached when Core\\FileTransfer::open opens an operator's [file_transfer.<name>] block over SFTP, FTPS or anonymous FTP, or over a local directory, and its connection lists, walks, reads as bytes or as chunks, writes atomically from any source, appends, moves, removes, makes and removes directories, and sets permissions and modified times; SFTP runs over a client in Rust with no C and no second event loop, verifies every host key against a pin or a known_hosts file, and signs in with a password, keyboard-interactive or a key; FTPS verifies its certificate, reuses its TLS session on every data connection and never connects to the address a PASV reply names; connections are pooled per block and reset before reuse; every path is judged against the block's root; and the rules, the feature proofs, the interop tests against OpenSSH and vsftpd and the website say so."
context: [crates/nvs-stdlib/src/imap/mod.rs, crates/nvs-config/src/imap.rs, docs/rules/core-classes/imap.md, docs/rules/core-api/tier-roster.md, crates/nvs-host/src/net.rs, crates/nvs-host/src/tls.rs]
stages:
  - id: 1
    title: the rules say what Core\FileTransfer is, and the roster no longer declines FTP and SSH
    status: done
    context: [docs/rules/core-classes/imap.md, docs/rules/core-classes/mail-transport.md, docs/rules/security/one-tls-client.md, docs/rules/security/net-address-policy.md, docs/rules/programs/framework-core-half.md, crates/nvs-stdlib/src/storage.rs, docs/agent/doc-style.md]
  - id: 2
    title: "nvs.toml reads [file_transfer.<name>] blocks and the file_transfer.connect grant"
    status: done
    context: [crates/nvs-config/src/imap.rs, crates/nvs-config/src/capability.rs, crates/nvs-config/src/secret.rs, crates/nvs-config/src/lib.rs]
  - id: 3
    title: "Core\\FileTransfer, its connection and its entries work over a directory block"
    status: done
    context: [crates/nvs-stdlib/src/imap/mod.rs, crates/nvs-stdlib/src/imap/directory.rs, crates/nvs-stdlib/src/io.rs, crates/nvs-stdlib/src/registry.rs, crates/nvs-stdlib/src/byte_source.rs]
  - id: 4
    title: every member works over FTPS and anonymous FTP
    status: done
    context: [crates/nvs-stdlib/src/mail/smtp.rs, crates/nvs-host/src/net.rs, crates/nvs-host/src/tls.rs, crates/nvs-stdlib/src/imap/session/tests.rs]
  - id: 5
    title: "nvs-ssh speaks the SSH transport: key exchange, ciphers, host keys and rekeying"
    status: done
    context: [Cargo.toml, deny.toml, crates/nvs-host/src/net.rs]
  - id: 6
    title: nvs-ssh signs in with a password, keyboard-interactive or a key, and opens the SFTP subsystem
    status: done
    context: [Cargo.toml, crates/nvs-config/src/secret.rs]
  - id: 7
    title: every member works over SFTP, with pipelined reads and writes
    status: done
    context: [crates/nvs-stdlib/src/byte_source.rs, crates/nvs-runtime/src/ctx/held.rs]
  - id: 8
    title: interop tests run against OpenSSH and vsftpd on Linux, and fuzz targets cover every parser
    status: done
    context: [.github/workflows/ci.yml, fuzz/Cargo.toml, docs/agent/testing.md]
  - id: 9
    title: connections are pooled per block, and nvs prints a server's host key for the operator to pin
    status: done
    context: [crates/nvs-runtime/src/pool.rs, crates/nvs-stdlib/src/mail/pool.rs, crates/nvs-cli/src/main.rs]
  - id: 10
    title: the feature proofs of every new member
    status: done
    context: [docs/agent/testing.md, docs/agent/prose.md]
  - id: 11
    title: the help, the reference and the website say how a program transfers files
    status: done
    context: [docs/agent/prose.md, website/src/data/changes.json, website/src/content/docs/guides/how-to-use/receiving-mail.mdx]
  - id: 12
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: config
    stage: 2
    name: "a [file_transfer.<name>] block boots with each protocol, and each refused shape fails at boot with a message naming the key"
    run: [cargo, test, --test, file_transfer_config]
    timeout: 1800
  - id: directory-round-trip
    stage: 3
    name: "every member of a connection works over a directory block, and a file written reads back"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/file-transfer-a-directory-block-runs-every-member.nvst]
    timeout: 1800
  - id: root
    stage: 3
    name: "a path that leaves the block's root, or holds a NUL, CR or LF, throws before anything is sent"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/file-transfer-a-path-that-leaves-the-root-throws.nvst]
    timeout: 1800
  - id: ftps
    stage: 4
    name: "every member works over explicit and implicit FTPS and anonymous FTP against the in-process server, and a PASV address is never connected to"
    run: [cargo, test, --lib, file_transfer::ftp]
    timeout: 1800
  - id: ssh-transport
    stage: 5
    name: "nvs-ssh completes every key exchange and cipher it offers against the test server, refuses an unpinned host key, and rekeys"
    run: [cargo, test, --test, ssh_transport]
    timeout: 1800
  - id: ssh-auth
    stage: 6
    name: "nvs-ssh signs in with a password, keyboard-interactive and each key type, encrypted keys included, and opens the SFTP subsystem"
    run: [cargo, test, --test, ssh_auth]
    timeout: 1800
  - id: sftp
    stage: 7
    name: "every member works over SFTP against the test server, and a 16 MiB read takes the counted number of round trips"
    run: [cargo, test, --lib, file_transfer::sftp]
    timeout: 1800
  - id: interop
    stage: 8
    name: "every member works against a real OpenSSH sshd and a real vsftpd on Linux"
    run: [bun, nv, linux-test, --test, file_transfer_interop]
    timeout: 3600
  - id: pool
    stage: 9
    name: "a pooled connection is reused only after its handles are closed and its state is reset, and a request never sees another's"
    run: [cargo, test, --lib, file_transfer::pool]
    timeout: 1800
  - id: proofs
    stage: 12
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, file-transfer]
    timeout: 600
  - id: close
    stage: 12
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, file-transfer]
    timeout: 900
---

# a program reads and writes files on FTP, FTPS and SFTP servers

## Why

`rule:core-api/tier-roster` declines `ftp` and `ssh2` "by test 1 and a thin audience"
(`docs/rules/core-api/tier-roster.md:61`). The user reverses that: a web application exchanges files
with partners, banks, printers, payment providers and legacy systems over SFTP and FTPS every day, and
"run the `sftp` binary through `Core\Process`" is not an answer for a web server.

The roster's reason was also wrong in one place. It says "`Core\Storage` and the outbound address
policy cover FTP", but `Core\Storage` is local disk only and has no backend interface
(`crates/nvs-stdlib/src/storage.rs:5`, `rule:programs/framework-core-half`). Today a program has no way
to reach an FTP server at all.

The user's ask is "full FTP and SFTP: everything a web application or service actually needs". This
goal settles that scope below, and builds it the way `Core\Imap` is built: an operator's block in
`nvs.toml`, a capability grant, the host's own reactor and TLS client, one connection object, and a
directory backend for tests and examples.

## Standing decisions

**The debug-viewer work in the tree is finished by the person editing it (the user's call, d15).**
They run `cargo fmt`, restamp `tools:cli/the-debug-viewer` and commit it; the loop then claims
`DONE` again. A loop session does not stamp that feature itself.

**A loop session runs that one stamp (the user's call, d16).** The session that found the three
keys true could not run `bun nv site --stamp` of them, so the user allowed it for loop sessions.
The next session ran it for `tools:cli/the-debug-viewer`'s page, `about.md` and help, and
committed `website/site.lock.json`.

**A loop session finishes the debug viewer's website checks (the user's call, d17).** After the
stamp, `close` named four more reds from the same commits. The changes entry, the newcomer review
of the page, its snippet and `changes.json`, and the page's questions are the loop's to do and stamp.

**FTP and SFTP are in `Core`, Native (the user's call: reverse the decline).** The roster places
`Core\FileTransfer` with `Core\Imap` and `Core\Mail`'s transport: Native by test 3, because it waits on
the outside world, over the runtime's own reactor (`crates/nvs-host/src/net.rs:246`) and its one TLS
client (`rule:security/one-tls-client`). `soap` stays declined. `Core\Storage` stays local disk, and
the roster's sentence about it is rewritten to the truth.

**One API for every protocol, chosen by the operator.** A program names a block, never a protocol:
`Core\FileTransfer::open('partner')` returns a `Core\FileTransfer\Connection`, and the block's
`protocol` says whether that is SFTP, FTPS or a local directory. The same code runs against a
directory in tests and against the partner's server in production. This is
`rule:core-classes/net-one-api-three-transports`'s shape. The class name and the block name are
checked with `bun nv names --check` in stage 1; if it names a better one, the session takes it and
renames every use in this file.

**The block.** `[file_transfer.<name>]`, modelled on `[imap.<name>]` (`crates/nvs-config/src/imap.rs`):

| Key | Meaning |
|---|---|
| `protocol` | `sftp`, `ftps` or `ftp`. Unset with `directory` set, the block is a directory. |
| `host`, `port` | Port defaults: 22 for `sftp`, 21 for `ftps` and `ftp`, 990 for `ftps` with `tls = "implicit"`. |
| `tls` | FTP only: `explicit` (AUTH TLS, the default), `implicit` or `none`. |
| `user` | Unset on `ftp`/`ftps`, the sign-in is `anonymous`. Required on `sftp`. |
| `password`, `password_file` | A secret, as `[imap]` reads it (`crates/nvs-config/src/secret.rs`). |
| `key_file`, `key_passphrase_file` | SFTP only: an OpenSSH or PKCS#8 private key, and its passphrase. |
| `host_key` | SFTP only: one or more `SHA256:` fingerprints the server's host key must match. |
| `known_hosts_file` | SFTP only: an OpenSSH `known_hosts` file, read instead of `host_key`. |
| `tls_ca_file` | FTPS only: replaces the trust anchors for this block, as `[imap]`'s does. |
| `tls_pin`, `tls_verify_host`, `tls_verify`, `tls_min_version` | FTPS only: the relaxations every client block takes, each under its `[capabilities.tls]` grant, which goal `tls-relax-every-client` builds. The control and data connections both go through `NvsTls::over_policy` with the block's policy. |
| `root` | The remote folder every path is relative to. Unset, the login folder. |
| `directory` | A local folder that replaces the server, for tests, examples and development. |
| `timeout` | Idle time per operation, as `[imap]`'s `timeout`. |
| `pool`, and the pool bounds | As `[mail.<name>]`'s (`nvs_config::mail::POOL_DEFAULTS`). |

**What fails at boot**, each with a message naming the key, as `[imap]` and `[mail]` do:

- an `sftp` block with neither `host_key` nor `known_hosts_file`. There is no trust on first use: a
  first connection that trusts whatever key it sees is the one an attacker in the middle answers;
- `protocol = "ftp"` beside a `password` or `password_file`. This is `rule:core-classes/mail-transport`'s
  rule for SMTP: plain FTP is allowed only for an anonymous sign-in, so no password ever crosses the
  network in clear text. A program that downloads public files from an anonymous FTP server works;
  one that signs in to a plain-FTP server does not, and the message says to ask for FTPS or SFTP;
- an SFTP key, `host_key` or `known_hosts_file` on an FTP block, or `tls` on an SFTP block, since each
  would be read and never used;
- `directory` beside `host`.

**Stage 2's choices, as built** (`crates/nvs-config/src/file_transfer.rs`):

- **There is no `tls = "none"`.** `protocol = "ftp"` is plain FTP and `ftps` is FTP over TLS, whose
  `tls` is `explicit` or `implicit` only. A `tls = "none"` would be a second spelling of `ftp`, which
  `rule:core-api/shape-rules` R17 forbids, so `tls` on an `ftp` block is refused.
- **`key_passphrase` has an inline sibling**, as every secret pair in `crates/nvs-config/src/secret.rs`
  does; the census there fails on a `_file` with no inline half.
- **`known_hosts_file` is parsed by hand** (`nvs_config::file_transfer::known_hosts_for`), with
  `hmac` and `sha1` for hashed lines, so `nvs-config` takes no SSH crate. It returns the key blobs and
  the `@revoked` ones. Stage 7's client calls the same function on the file when it opens a
  connection. The file is re-read per new connection, which spends one small read per SSH handshake
  and lets a removed line take effect at once.
- **`key_file`'s PEM label is checked at boot** (OpenSSH, PKCS#8 or encrypted PKCS#8); stage 6 parses
  the key.
- **An empty block boots**, as `[imap]`'s does, because the shipped default file shows
  `[file_transfer.partner]` with every key commented out. Stage 3's `open` throws for it.
- **The TLS relaxations on a non-`ftps` block are refused by `crates/nvs-config/src/tls_relax.rs`**,
  which every client block shares, not by `file_transfer.rs`.

**Stage 3's choices, as built** (`crates/nvs-stdlib/src/file_transfer/`):

- **`readStream` returns a new class, `Core\FileTransfer\Chunks`.** A return type cannot be the
  `Core\Bytes::Chunks` alias, which is for parameters only, as `Core\Http\Chunks` shows. Its elements
  are `tainted bytes`, so it feeds every member that takes `Core\Bytes::Chunks`.
- **A server block's `open` throws `IOError`** until stages 4 and 7 add its backend.
- **A directory block also refuses a `.` part and a part with `\` or `:`**, so the same block behaves
  the same way on Windows, where those are a separator or a drive.
- **`setPermissions` and `setModifiedAt` on a directory block change files only**, through
  `nvs_runtime::capability::set_attributes`, which opens the file beneath its folder.
- **A closed connection throws `LogicError`** naming the member, as a closed `Core\IO\File` does.

**Stage 4's choices, as built** (`crates/nvs-stdlib/src/file_transfer/ftp.rs`):

- **`TYPE I` is sent once, after the sign-in**, not before each transfer: no command the backend
  sends changes the type, so a second `TYPE I` is a round trip for the same result. Stage 9's pool
  reset sends it again.
- **A call during an unfinished download ends it.** The control connection is closed and opened
  again, signed in, for the call, and the old download's next read throws `IOError` naming the
  cause. A download or upload dropped before its end does the same. A socket failure marks the
  control connection broken, and the next call opens it again.
- **`NvsTls::over_resuming` and `nvs_host::tls::Resuming`** are the per-connection store: a copy
  of `config_for`'s config with `Resumption::in_memory_sessions(2)`. An upload sends
  `close_notify` and reads to the end, so the server's TLS 1.3 tickets for the next data
  connection are read.
- **`metadata` without `MLST` lists the parent folder** and adds `SIZE` and `MDTM` for a file.
  `setModifiedAt` needs `MFMT` in `FEAT` (vsftpd has none) and otherwise throws `IOError` naming it.
- **`move` over an existing file**: `RNFR`/`RNTO`, and when `RNTO` fails over a file, `DELE` and
  the rename once more.
- **A path that starts with `-` is sent as `./-…`**, so vsftpd does not read it as a `LIST` option.
  A name byte that is not UTF-8 is read as U+FFFD.

**Stage 5's choices, as built** (`crates/nvs-ssh/src/`, recorded in `rule:core-classes/ssh-client`):

- **The client reads the server's `KEXINIT` before it sends its own**, so it can leave ChaCha20 out
  when the server has no strict key exchange. Negotiation takes the client's first common name, so
  a list already sent could not be changed. It costs no round trip.
- **The MAC lists name `hmac-sha2-256-etm@openssh.com` and `hmac-sha2-256`, never used**, because
  some servers refuse a `KEXINIT` with no MAC name they know.
- **`ssh-key` is 0.6** (`std`, `ecdsa`, `encryption`), the last release that is not a release
  candidate. `cargo deny check` is green, with duplicate warnings only: it brings the `digest 0.10`
  generation of `sha2`, `aes`, `chacha20` and siblings. Move to 0.7 once it is released.
- **The transport is split by concern**: `wire.rs` (RFC 4251 types), `cipher.rs` (packet protocol
  and the three AEADs), `kex.rs` (negotiation, ECDH, exchange hash, key derivation), `hostkey.rs`
  (signature checks, fingerprints, `HostKeys`) and `transport.rs` (the state machine).
- **`HostKeys` is three lists** (`fingerprints`, `keys`, `revoked`), so `nvs-ssh` takes no
  `nvs-config` type. Stage 7 fills it from `host_key` or from `known_hosts_for`'s blobs.
- **The test server's RSA host key is a fixed PKCS#8 file**, `crates/nvs-ssh/tests/keys/rsa-host.p8.der`,
  because `ring` cannot generate RSA keys. Its Ed25519 and ECDSA keys are generated per test.
- **`Config::rekey_after_bytes` and `rekey_after` are public fields**, so a test sets a small
  threshold. Neither is an `nvs.toml` key.

**Stage 7's choices, as built** (`crates/nvs-ssh/src/sftp.rs`, `crates/nvs-stdlib/src/file_transfer/sftp.rs`,
recorded in `rule:core-classes/file-transfer`):

- **A round trip is counted by generation**: a wait counts when its request was sent after the
  previous counted wait began (`Wire::waits`), so the count does not depend on how the socket splits
  the bytes. A 16 MiB upload and download each wait 9 times; the bound is 10.
- **Calls share the connection.** Unlike FTP, a call during a download does not end it. A dropped
  download or upload queues `CLOSE` and discards the replies still in flight (`Wire::forget`).
- **A download reads to `EOF`, with no `STAT` first.** A short read drops the later reads and goes
  on from where it stopped.
- **An append `FSTAT`s the handle** and writes at the size, because some servers ignore `APPEND`.
- **The key file is parsed per new connection**, since `PrivateKey` (ring key pairs) is not `Clone`.
  An encrypted key pays bcrypt again per connection; stage 9's pool makes that rare.
- **`setModifiedAt` sets the access time too**, since `SETSTAT` sets both.
- **Measured**: about 36 KiB per connection, at most about 196 KiB per download on loopback.

**Stage 8's choices, as built** (`crates/nvs-cli/tests/file_transfer_interop.rs`, recorded in
`rule:core-classes/file-transfer` § *Interop* and `rule:core-classes/ssh-client` § *Padding*):

- **The interop test is in `nvs-cli` and runs a real program through `nvs run`**, not through
  `Sftp::over` in `nvs-stdlib`, whose backends are private. It reaches `open`, the grant and the
  block's boot checks too, and it needs no new public seam.
- **Each server runs in inetd mode** (`sshd -i`, `vsftpd` with `listen=NO`): the test accepts on its
  own loopback port and starts one server per connection on the socket. No port is guessed, and
  nothing waits for a server to be ready.
- **vsftpd signs in as `anonymous`, and `sshd` with keys only.** An unprivileged server cannot check
  a local password (`run_as_launching_user`, and `sshd` without root). The FTPS cases force TLS on the
  sign-in and on data, with `require_ssl_reuse`. The password sign-ins stay the in-process servers'.
- **`NVS_INTEROP=1` in CI's Linux `tests` leg** makes a missing server fail the case. Elsewhere the
  case prints why and passes. The file is `#![cfg(unix)]`, since a socket is the server's stdin.
- **It found a real bug:** ChaCha20-Poly1305 packets counted the length field in their 8-byte
  alignment, which OpenSSH does not, so every connection to OpenSSH failed at its first encrypted
  packet. The test server shares the code, so stages 5 to 7 could not see it.

**Stage 9's choices, as built** (`crates/nvs-stdlib/src/file_transfer/pool.rs`,
`crates/nvs-cli/src/host_key.rs`, recorded in `rule:core-classes/file-transfer` § *The pool* and
§ *Declined*, and `rule:core-classes/ssh-client`):

- **The reset runs at acquire** (`Transport::reset`), as `rule:security/db-pool-reset-is-a-boundary`
  says, since a release in `Ctx`'s `Drop` does no I/O. FTP sends `TYPE I`; SFTP reads the replies of
  the `CLOSE`s the last request sent (`Wire::settle`), drops every reply nobody took and sends `STAT
  .`. A failed reset closes the connection and opens a new one.
- **An SFTP connection is poolable with `CLOSE` replies still in flight** (every id in `sent_in` is
  in `ignored`), so a dropped download does not cost a new connection. A request that still holds a
  download or upload when it ends closes the connection (`Rc::strong_count` of the link).
- **The key is `file_transfer:<name>` scoped to the generation**, with no TLS policy hash: the block
  alone decides the policy. A directory block is never pooled.
- **The command is `nvs config host-key <host> [--port <n>]`**, under `nvs config` because its
  output is a line of `nvs.toml`; it is that namespace's one subcommand that reads the network. It
  takes the host, not a block name, because an `sftp` block with no pin does not boot.
- **It opens one connection per key type** (Ed25519, ECDSA P-256, P-384, RSA), each a
  `nvs_ssh::Transport::scan`: one host-key algorithm offered, the signature checked, the key kept, and
  `DISCONNECT` before any key is derived. A type the server lacks fails negotiation and is left out.

**Stage 10's choices, as built** (the proofs under `docs/examples/core/FileTransfer*`,
`benches/members/core/FileTransfer*` and `tests/hostile/core/FileTransfer*`):

- **`perf` and `reviewed` are paid in stage 12, not here.** A perf figure hashes every string of
  `file_transfer/mod.rs`, and stage 11 and the newcomer review rewrite its cards, so a figure
  recorded in stage 10 would be stale before the gate. The release build and 25 measurements are
  spent once, after the last edit. The check `proofs` moves to stage 12 with them.
- **The proofs found five faults, each fixed in 3311c30c07**: a directory block followed links
  (now a listed link is an entry of kind link, never stat'ed through, and `metadata`/`exists` read
  the kind from the parent's listing, one listing per call); `setModifiedAt` panicked on a time
  before 1601 on Windows (now `IOError`); a file made read-only on Windows could not be changed
  back (`beneath::Open::attributes`, `FILE_WRITE_ATTRIBUTES`); an empty block's `open` message
  said no block existed; `Entry::path`'s card claimed a tainted value passes to every method.
- **A path parameter stays a `Qual::Sink`.** A path from `list` or `walk` is `tainted`, so
  passing it back needs `Core\Taint::assertTrusted`. The writers asked to accept tainted paths,
  since the runtime judges every path. Declined: the sink is the same as `Core\IO`'s, and the
  judge stops a path from leaving the root but not a partner's server from naming which file
  inside it a program deletes. The card now says to check the path first.
- **Entry's tests are one new case** (`tests/conformance/core/file-transfer-an-entry-gives-its-paths-kind-size-time-and-permissions.nvst`)
  plus `covers:` markers on the directory case, the interop test and `every_listing_form_is_parsed`.

**Stage 6's choices, as built** (`crates/nvs-ssh/src/`, recorded in `rule:core-classes/ssh-client`):

- **`nvs_ssh::Client` is the one type stage 7 drives**: `Client::new(Config, HostKeys,
  Credentials)`, then `feed`, `take_output`, `next_event` (a `ChannelEvent`: `Open`, `Data`, `Eof`,
  `Closed`), `send` for SFTP bytes, `pending` and `close`. It runs the transport, then `auth.rs`'s
  `SignIn`, then `channel.rs`'s `Channel`. `PrivateKey::from_file(text, passphrase)` is in
  `key.rs`, and the test server's `HostKey` wraps it, so signing is written once.
- **No `none` request and no `PK_OK` query.** The first method the credentials hold is sent at
  once, and a refusal's list picks the next. Each method is tried once. A password-only block on a
  server with only keyboard-interactive costs one refused `password` request first.
- **RSA without `server-sig-algs` signs `rsa-sha2-512`**, and a list with neither SHA-2 name skips
  `publickey`.
- **An encrypted PKCS#8 key is declined**, and `nvs-config`'s boot check now refuses its label
  with the `ssh-keygen -p` that converts it. A passphrase beside an unencrypted key is an error.
- **`d mod (p-1)` and `d mod (q-1)` are computed in `key.rs`'s `modulo`**, shift and masked
  subtract, so its steps depend only on the sizes.
- **The channel grants 2 MiB and takes 32 KiB packets**, as OpenSSH does, and grants again when
  half is taken by the layer above. Data sent before the subsystem opens waits, so stage 7 can
  queue `SSH_FXP_INIT` early.
- **The client keys under `crates/nvs-ssh/tests/keys/`** are fixtures made with `ssh-keygen` and
  `openssl genpkey`. The encrypted ones take the passphrase `correct horse`.

**The grant.** `[capabilities.file_transfer] connect = ["partner"]` lists the blocks a program may
open, as `[capabilities.imap] connect` does (`crates/nvs-config/src/capability.rs:201`). The host is
written by the operator, so it is not judged by `rule:security/net-address-policy`, exactly as an
`[imap]` host is not (`crates/nvs-stdlib/src/imap/mod.rs:918`).

**The connection's members.** The names follow `Core\IO`'s (`crates/nvs-stdlib/src/io.rs:100`-`:331`),
so a programmer who knows one knows the other. Every path is a `CoreTy::Text(Qual::Sink)`, so a
`tainted` value from a request does not compile until the program cleans it, as a `Core\IO` path does
not. It is not `CoreTy::Path`, which makes a relative string literal absolute against the script's
folder: right for a local path, wrong for a path below a server's root (stage 3 found it).

- `list(string $folder = ''): Core\FileTransfer\Listing` gives one `Entry` per item in the folder,
  without `.` and `..`, as the server sends them. It is an iterator, as `Core\IO\Walk` is in the
  `file-scan` goal, and reads the listing while the loop runs.
- `walk(string $folder = ''): Core\FileTransfer\Walk` gives every entry below the folder, depth-first,
  siblings in name order, reading one folder per step, exactly as `file-scan`'s `Core\IO::walk` does.
  A link is reported and never followed.
- `exists(string $path): bool` and `metadata(string $path): Core\FileTransfer\Entry`; `metadata`
  throws `IOError` for a path that does not exist.
- `readBytes(string $path): tainted bytes` returns the whole file. It asks the server for the size
  first, and a file larger than the request's remaining memory throws `IOError` before a byte is
  read, as `Core\Imap`'s `fetch` does (`docs/rules/core-classes/imap.md:24`).
- `readStream(string $path, uint $offset = 0): Core\Bytes::Chunks` gives the file as tainted chunks of
  at most 64 KiB, starting at `$offset`, so a download that was cut off resumes. It feeds
  `Core\IO::writeStream`, `Core\Response::startStream`, `Core\Zip\Writer::add` and `Core\Hash::of`.
- `write(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content, bool $atomic = true): uint`
  writes from every source `rule:core-api/a-member-takes-the-source-the-program-holds` names, a
  `Core\IO\File` among them, and returns the bytes written. With `$atomic`, it writes
  `<name>.<16 hex>.part` in the same folder and renames it over `$path` when the last byte is
  acknowledged, so a partner polling the folder never picks up half a file. A failed write removes the
  part file. `$atomic = false` writes `$path` directly, for a server that forbids renames.
- `append(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content): uint` writes at the end of
  the file, so an upload that was cut off resumes after `metadata($path)->size()`.
- `move(string $from, string $to): void` renames and replaces `$to` if it exists: SFTP uses
  `posix-rename@openssh.com` where offered, else removes `$to` first; FTP uses `RNFR`/`RNTO`.
- `remove(string $path): void`, `makeDirectory(string $path): void` and
  `removeDirectory(string $path): void` behave as `Core\IO`'s members of the same name do, recursion
  included, and stage 3 copies their exact semantics from `io.rs` into the rule.
- `setPermissions(string $path, uint $mode): void` (SFTP `SETSTAT`, FTP `SITE CHMOD`) and
  `setModifiedAt(string $path, Core\Time\Instant $at): void` (SFTP `SETSTAT`, FTP `MFMT`). A server
  that does not support one throws `IOError` naming the command.
- `close(): void` ends the connection early. Otherwise it ends with its request or run.

**`Core\FileTransfer\Entry`** has `path()`, `relativePath()`, `name()`, `isFile()`, `isDirectory()` and
`isLink()` with the meaning `file-scan` gives `Core\IO\Entry`, plus `size(): ?uint`,
`modifiedAt(): ?Core\Time\Instant` and `permissions(): ?uint`. A remote listing already carries those
three (MLSD facts, SFTP attributes), so they cost nothing extra, unlike on a local disk. Each is `null`
when the server does not send it. Every string is `tainted`: the server chose it.

**Declined**, each named so it is not re-proposed:

- **Plain FTP with a password**, for the reason above. Anonymous plain FTP is allowed.
- **Active-mode FTP (`PORT`/`EPRT`).** The server would connect in to the program, which needs an
  open inbound port and breaks behind NAT. Passive mode reaches every server a web host can reach.
- **ASCII transfer mode.** Every transfer is `TYPE I`. Changing line endings corrupts binary files,
  and a program converts text itself.
- **FXP**, a server-to-server copy through the program, and remote `copy` in general: SFTP v3 and FTP
  have no portable copy command.
- **SCP and running commands over SSH.** The SSH client opens the `sftp` subsystem and nothing else:
  no `exec`, no shell, no port forwarding, no agent forwarding. `Core\Process` runs a real `ssh` for
  the rest. OpenSSH itself deprecates the SCP protocol.
- **An SSH agent.** A key comes from a secret file only (`rule:security/secret-has-no-ambient-source`).
- **Trust on first use**, for the reason above. Stage 9's command prints the key for the operator to
  pin.
- **FTPS client certificates, proxies (SOCKS, HTTP CONNECT) and FTP over HTTP.** Nobody has asked for
  one. Each is additive later, and no block key is reserved for it.
- **SSH compression, the CBC and CTR ciphers, `hmac-sha1`, `ssh-rsa` (SHA-1) signatures, `ssh-dss`,
  and the Diffie-Hellman groups.** Each is weak, or needs primitives `ring` does not expose. What is
  offered (below) covers OpenSSH 6.5 and later, AWS Transfer Family, Azure Blob SFTP and Windows'
  OpenSSH server.
- **The post-quantum hybrid key exchanges** (`mlkem768x25519-sha256`, `sntrup761x25519-sha512`).
  `ring` has no ML-KEM. Every server that offers them also offers `curve25519-sha256`. When the
  dependency gains ML-KEM, it is added first in the list and no block changes.
- **A `Core\Storage` disk on a remote server.** `rule:programs/framework-core-half` keeps remote
  backends out of `Core\Storage`. A program that wants both writes to the connection.

**SSH is written in Rust in a new crate, `crates/nvs-ssh`, with no C and no async runtime.**

- `russh` needs a tokio runtime, which `rule:concurrency/one-scheduler` declines, for the reason
  `Cargo.toml:1151` declines `sqlx` and `tokio-postgres`. `ssh2` binds libssh2, a C library with its
  own history of memory-safety advisories, and needs a raw socket the reactor does not own. Both are
  declined, in the crate's `Cargo.toml` comment as `imap-codec`'s choice is explained at
  `Cargo.toml:1085`.
- `nvs-ssh` is sans-I/O: it turns bytes in into bytes out and events, and `nvs-stdlib` drives it over
  `NvsTcp`, as `imap-codec` is driven (`crates/nvs-stdlib/src/imap/session.rs:1`). It has
  `unsafe_code = "forbid"` from the workspace and is not on `UNSAFE_CRATES`.
- **Every primitive comes from `ring` 0.17**, which rustls already links: X25519 and P-256/P-384 ECDH
  (`ring::agreement`), `chacha20-poly1305@openssh.com` (`ring::aead::chacha20_poly1305_openssh`),
  `aes128-gcm@openssh.com` and `aes256-gcm@openssh.com` (`ring::aead`), SHA-256/512 and HMAC, and
  verification and signing for Ed25519, ECDSA P-256/P-384 and RSA with SHA-256/512.
- **Keys are parsed with the `ssh-key` crate**, parsing only, with its `encryption` feature for
  passphrase-protected OpenSSH keys (bcrypt-pbkdf). Every signature is made and checked by `ring`. The
  `rsa` crate is not added: it carries RUSTSEC-2023-0071, a timing side channel in its private-key
  operations. Stage 5 confirms `ssh-key` and its features pass `deny.toml` (MIT/Apache-2.0); if one
  does not, the key formats are parsed by hand in `nvs-ssh`.
- **What is offered, in order.** Key exchange: `curve25519-sha256`, `curve25519-sha256@libssh.org`,
  `ecdh-sha2-nistp256`, `ecdh-sha2-nistp384`. Host keys: `ssh-ed25519`, `ecdsa-sha2-nistp256`,
  `ecdsa-sha2-nistp384`, `rsa-sha2-512`, `rsa-sha2-256`. Ciphers: `chacha20-poly1305@openssh.com`,
  `aes256-gcm@openssh.com`, `aes128-gcm@openssh.com`. No MAC is negotiated, since every cipher is an
  AEAD. Compression: `none`.
- **Strict key exchange is always offered** (`kex-strict-c-v00@openssh.com`), which closes the Terrapin
  prefix-truncation attack. When the server does not offer it, ChaCha20-Poly1305 is not used, and an
  AES-GCM cipher is, which Terrapin does not affect.
- **Rekeying** happens after 1 GiB in either direction or one hour, as OpenSSH does, and whenever the
  server asks.
- **Sign-in** tries what the block holds, in the server's order: `publickey`, then `password`, then
  `keyboard-interactive` answering each prompt with the password (many servers offer only that). A
  banner from the server is read and discarded.
- **SFTP is protocol version 3** (draft-ietf-secsh-filexfer-02), the version OpenSSH and every hosted
  service speak, with the `posix-rename@openssh.com` and `fsync@openssh.com` extensions where offered.

**FTP is written by hand in `crates/nvs-stdlib/src/file_transfer/ftp.rs`**, as SMTP is in
`mail/smtp.rs`: a line protocol needs no crate.

- `FEAT` is read once after sign-in, then `OPTS UTF8 ON` when offered.
- `AUTH TLS` then `PBSZ 0` and `PROT P` for `explicit`, TLS from the first byte for `implicit`, both
  through `NvsTls`, always verified. The data connection is encrypted too, never `PROT C`.
- **Every data connection resumes the control connection's TLS session**, because vsftpd's
  `require_ssl_reuse` and FileZilla Server refuse one that does not. That needs a per-connection
  resumption store in the rustls `ClientConfig`; stage 4 adds it to `NvsTls` for this caller only.
- **Passive mode, `EPSV` first, then `PASV`.** The address in a `PASV` reply is ignored, and the data
  connection goes to the control connection's peer address with the reply's port. A server that names
  another address is how FTP bounce and server-side request forgery work, and curl does the same.
- Listings use `MLSD`/`MLST` where `FEAT` names them. Otherwise `LIST` is parsed in the Unix `ls -l`
  form and the DOS/IIS form, and a line in neither form is skipped and counted. `SIZE` and `MDTM` fill
  `metadata` without MLST.
- `REST` resumes `readStream` at an offset, and `APPE` is `append`.

**Paths are judged before they are joined** (`rule:security/writes-open-beneath-a-handle`'s order).
Each path is split on `/`, and a part that is `..`, empty, or holds NUL, CR or LF throws `RuntimeError`
before a byte is sent. An absolute path throws too: every path is relative to `root`. CR and LF matter
most on FTP, where a file name is part of a command line and `a\r\nDELE b` would send a second command.
The judged path is joined to `root` on the client. Symbolic links inside `root` on the server are the
server's own access control and are not resolved by the client.

**Bounds**, each a named constant with its reason in the code, and none of them a new `nvs.toml` key
(the user's call: no new limits):

- an FTP reply line at most 8 KiB, a multi-line reply at most 1 MiB, a listing line at most 64 KiB;
- an SSH packet at most 256 KiB (OpenSSH's own maximum), an SFTP message at most 256 KiB, and the
  version line and banner at most 64 KiB, as `Core\Imap`'s greeting cap is;
- a `walk` at most 64 folders deep, as `file-scan`'s walk is.

**Pipelining.** An SFTP read or write keeps up to 64 requests of 32 KiB in flight, as OpenSSH's `sftp`
does, so a transfer over a 50 ms link is not one round trip per 32 KiB. **What it spends:** up to 2 MiB
of buffers per transfer in progress, attributable to its request and charged to its memory ceiling, and
freed when the transfer ends. An FTP transfer holds one 64 KiB block. An SSH connection holds two packet
buffers of 256 KiB and the cipher state; an FTP connection holds its line buffer and, for FTPS, two
rustls connections. Stages 4 and 7 measure each and write the figures into the rule.

**Connections are pooled per block** (stage 9), because signing in to SFTP or FTPS costs several round
trips and a key exchange, and latency on the request path comes before simplicity. The pool is
`nvs_runtime::pool` under the key `file_transfer:<name>`, with `[mail]`'s defaults
(`crates/nvs-runtime/src/pool.rs:171`). **Request isolation comes first:** a connection goes back to the
pool only when it has no open SFTP handle, no unfinished FTP data connection and no unread reply.
Nothing a request does survives into the next one: FTP never sends `CWD` (every path is sent whole),
and the reset sends `TYPE I` again. A connection that fails any of these is closed, not
returned. A block's credentials are the pool's key, so a reload that changes them starts a new pool.
`pool = false` opens one connection per `open`.

**Tests.** An in-process FTP server in the tests (`crates/nvs-stdlib/src/file_transfer/ftp/tests.rs`),
on loopback with the test TLS config from `crate::mail::localhost`, as `Core\Imap`'s `Fake` server is
(`crates/nvs-stdlib/src/imap/session/tests.rs:27`). `nvs-ssh` has a test-only server role behind the
crate feature `test-server` (key exchange from the server's side, password, keyboard-interactive and
key sign-in, and an SFTP server over a temporary folder), so every SSH and SFTP test runs on every CI
runner, Windows and macOS included. Real interop is stage 8's: OpenSSH `sshd` and `vsftpd` started by
the test on Linux, unprivileged on a random port.

**Lanes.** Stages 1 to 3 run in order. Stage 4 (FTP, `nvs-stdlib`) and stages 5 and 6 (`nvs-ssh`)
touch disjoint files and can run side by side once stage 3 has landed. Stage 7 needs stages 3 and 6.
Stages 8 and 9 need 4 and 7, and touch disjoint files. Stage 10's proof files go to writing subagents.

**What stops it.** One attempt per item and two sessions per stage. A stage that does not close in two
sessions writes what holds it in the handoff, and the next session splits it. An interop failure that
is a real server's bug and not ours is recorded in the rule with the server and version, and worked
around only when the server is one stage 8 names.

## Stages

### 1. the rules say what Core\FileTransfer is, and the roster no longer declines FTP and SSH

- [x] `docs/rules/core-classes/file-transfer.md:1`: the rule, added the way `docs/agent/doc-style.md`
  says, from this file's standing decisions: one API over a block, the block and what fails at boot,
  the grant, the members and `Entry`, paths judged before joined, the bounds, pipelining, the pool and
  its reset, and what each costs. Its Declined list is this file's.
- [x] `docs/rules/core-classes/ssh-client.md:1`: the SSH client's rule: sans-I/O in `nvs-ssh`, `ring`
  for every primitive, `ssh-key` for parsing only, the algorithm lists in order, strict key exchange,
  rekeying, sign-in order, SFTP v3 and its two extensions, and the declined algorithms with reasons.
- [x] `docs/rules/core-api/tier-roster.md:61`: `ftp` and `ssh2` leave the Declined list, which keeps
  `soap` alone, and `Core\FileTransfer` joins the Native placement at `:23`. The sentence claiming
  `Core\Storage` covers FTP is gone.
- [x] `docs/rules/programs/framework-core-half.md:13` and `crates/nvs-stdlib/src/storage.rs:5`:
  unchanged in meaning (remote backends stay out of `Core\Storage`), and each points to
  `Core\FileTransfer` for a program that reaches a remote server.
- [x] `bun nv names --check` over the new class and member names, and the result recorded here.
  The check reads `nvs meta --json`, which has no `Core\FileTransfer` until stage 3, so the names
  were judged against `tools/data/api-names.json` by hand. Every name passes but one:
  `Connection::metadata(string $path)` is a noun that takes an argument, which part 2 flags. It keeps
  `Core\IO::metadata`'s name, so stage 3 adds the `reads` row `Core\FileTransfer\Connection::metadata`,
  as `Core\Imap\Mailbox::folder` has, and runs `bun nv names --check` on the built binary.
- [x] `bun nv rules --render`, then `bun nv rules --check` is green.

### 2. nvs.toml reads [file_transfer.<name>] blocks and the file_transfer.connect grant

**Split:** none, one session.

- [x] `crates/nvs-config/src/file_transfer.rs:1`: the block, modelled on `crates/nvs-config/src/imap.rs`,
  with every key in the table, the defaults and every refusal in *What fails at boot*. `host_key`
  takes a string or an array; `known_hosts_file` is parsed at boot with `ssh-key`'s parser, or by
  hand if stage 5 drops the crate, and a file with no line for the host fails at boot.
  - [x] the struct in `tree.rs`, the defaults rows and the `default.toml` section
  - [x] `judge` with every refusal, and `canonicalize` with the trust checks
  - [x] `known_hosts_for`, by hand, with hashed lines and `@revoked`
  - [x] the two secret pairs and the `tls_relax.rs` block
- [x] `crates/nvs-config/src/lib.rs:87`: `pub mod file_transfer;` and the field on the config.
- [x] `crates/nvs-config/src/capability.rs:201`: `FileTransferConnect`, `file_transfer.connect`, beside
  `ImapConnect`, in each of its three match tables.
- [x] Reload: the blocks are reloadable as `[imap]`'s are, and the rule fragment that lists reloadable
  sections names them (`docs/rules/config/reloadability-is-its-own-field.md`).
- [x] `crates/nvs-config/tests/file_transfer_config.rs:1`: each protocol boots, each refusal fails
  naming its key, and a secret file's content never appears in a message. The check `config` runs it.

### 3. Core\FileTransfer, its connection and its entries work over a directory block

**Split:** none, one session.

- [x] `crates/nvs-stdlib/src/file_transfer/mod.rs:1`: `Core\FileTransfer::open`, the
  `Connection`, `Entry`, `Listing` and `Walk` classes, their registry rows and reference cards
  (`rule:core-api/reference-card`), the grant check, and the path judge. A protocol behind a trait
  with one implementation per backend, so stages 4 and 7 add a file each.
  - [x] the six class rows, their cards, the `Transport`, `Download` and `Upload` traits, the path
    judge, the atomic write and the three iterators are written
  - [x] `mod file_transfer;` and its `address` arm in `crates/nvs-stdlib/src/lib.rs`, and the
    classes in `crates/nvs-stdlib/src/classes.rs`
  - [x] the rosters in `crates/nvs-stdlib/src/instance.rs` and `registry.rs` (see the handoff)
  - [x] `cargo build` and `cargo clippy --all-targets -- -D warnings` green with the module compiled
- [x] `crates/nvs-stdlib/src/file_transfer/directory.rs:1`: every member over a local folder through
  the `fs.*` beneath-handle code `Core\IO` uses, as `crates/nvs-stdlib/src/imap/directory.rs` backs
  `Core\Imap`. `$atomic` writes and renames the part file the same way the remote backends will.
  - [x] the `nvs_runtime::capability::set_attributes` and `mode_of` doors, built and clippy-clean
  - [x] `Directory` implements `Transport`, written
  - [x] compiled with the module
- [x] `crates/nvs-stdlib/src/registry.rs`: the door table names `file_transfer.connect` for `open`.
- [x] The connection is held by the request through `hold_open_connection`
  (`crates/nvs-runtime/src/ctx/held.rs:793`), so it closes when the request or run ends.
- [x] `tests/conformance/core/file-transfer-a-directory-block-runs-every-member.nvst:1` and
  `tests/conformance/core/file-transfer-a-path-that-leaves-the-root-throws.nvst:1`: the checks
  `directory-round-trip` and `root` run them. A third case,
  `file-transfer-open-without-the-grant-throws.nvst`, opens a block the grant does not list.

### 4. every member works over FTPS and anonymous FTP

**Split:** none, one session. It can run beside stages 5 and 6.

- [x] `crates/nvs-host/src/tls.rs:113`: a constructor for a client config with its own resumption
  store, used by one FTPS connection for its control and data connections. Every other caller keeps
  the shared config.
- [x] `crates/nvs-stdlib/src/file_transfer/ftp.rs:1`: the control connection, `explicit`, `implicit`
  and `none`, sign-in, `FEAT`, `EPSV`/`PASV` with the reply's address ignored, `TYPE I`, and every
  member. `ftp/list.rs` parses MLSD facts, the Unix form and the DOS form.
- [x] `crates/nvs-stdlib/src/file_transfer/ftp/tests.rs:1`: the in-process server, and a test per
  member over explicit, implicit and anonymous plain FTP, a `PASV` reply naming another address that
  is never connected to, a data connection that does not resume the session refused by the server
  side, a reply line past its bound, and a `LIST` fixture per form with odd names (spaces, a name
  starting with `-`, a non-UTF-8 byte). The check `ftps` runs them.
- [x] The memory of one FTPS connection and one transfer is measured and written into the rule.
  - [x] measured: 28 KiB per signed-in FTPS connection, 100 KiB per download holding one chunk
    (`the_memory_of_a_connection_and_a_transfer_is_bounded`, `ftp.rs`'s module doc)
  - [x] written into `docs/rules/core-classes/file-transfer` § *What it spends*

### 5. nvs-ssh speaks the SSH transport: key exchange, ciphers, host keys and rekeying

**Split:** none, one session. It can run beside stage 4.

- [x] `crates/nvs-ssh/Cargo.toml:1` and `Cargo.toml`: the crate, its `ring` and `ssh-key` dependencies
  with the comment explaining the choice and the declined crates, and the `test-server` feature.
  `cargo deny check` (or the `bun nv` gate that runs it) is green with them.
- [x] `crates/nvs-ssh/src/transport.rs:1`: the version exchange, the binary packet protocol with the
  packet bound, algorithm negotiation in the offered order, the four key exchanges, strict key
  exchange and the cipher choice it forces, the three ciphers, host-key signature checks for the five
  types, the fingerprint match against the pins or the `known_hosts` lines, and rekeying.
- [x] `crates/nvs-ssh/src/server.rs:1` behind `test-server`: the server side of the same.
- [x] `crates/nvs-ssh/tests/ssh_transport.rs:1`: every key exchange with every cipher, an unpinned
  host key refused before sign-in, a server without strict key exchange never given ChaCha20, a
  rekey after a test-only byte threshold, a packet past the bound refused. The check `ssh-transport`
  runs it.

### 6. nvs-ssh signs in with a password, keyboard-interactive or a key, and opens the SFTP subsystem

**Split:** none, one session.

- [x] `crates/nvs-ssh/src/auth.rs:1`: `publickey` for Ed25519, ECDSA P-256/P-384 and RSA with
  SHA-256/512, OpenSSH and PKCS#8 key files, encrypted keys with their passphrase; `password`;
  `keyboard-interactive`; the order of *Standing decisions*.
- [x] `crates/nvs-ssh/src/channel.rs:1`: one session channel, its window and flow control, and the
  `sftp` subsystem request. No other channel or request type is sent, and one the server opens is
  refused.
- [x] The test server signs in each way, and `crates/nvs-ssh/tests/ssh_auth.rs:1` covers every key
  type, an encrypted key with the right and the wrong passphrase, a server that offers only
  keyboard-interactive, and a wrong password. The check `ssh-auth` runs it.

### 7. every member works over SFTP, with pipelined reads and writes

**Split:** none, one session.

- [x] `crates/nvs-ssh/src/sftp.rs:1`: SFTP v3 messages, request ids, the message bound, and the two
  extensions; the test server's SFTP side over a temporary folder.
- [x] `crates/nvs-stdlib/src/file_transfer/sftp.rs:1`: every member over `nvs-ssh` on `NvsTcp`, with
  reads and writes pipelined 64 deep, `move` with and without `posix-rename@openssh.com`, and the
  request deadline polled while a transfer runs.
- [x] Rust tests beside it: each member against the test server, a 16 MiB `readStream` and `write`
  counted at no more than 16 MiB / (64 × 32 KiB) + 2 round-trip waits (a count, never a clock,
  `rule:programs/less-work-is-taken`), a reply with an unknown request id refused, and the memory of
  one connection and one transfer measured and written into the rule. The check `sftp` runs them.

### 8. interop tests run against OpenSSH and vsftpd on Linux, and fuzz targets cover every parser

**Split:** the fuzz targets go to one writing subagent while the session writes the interop tests.

- [x] `crates/nvs-cli/tests/file_transfer_interop.rs:1`: starts `sshd` with a temporary config and
  host key, unprivileged on a random port, and `vsftpd` with `ssl_enable`, `require_ssl_reuse` and a
  test user, and runs every member against each. Its environment is declared the way
  [testing.md](../agent/testing.md) § *A test holds on every CI runner* says, so it runs where both
  binaries are installed and says why it did not run elsewhere. The check `interop` runs it in WSL.
  - [x] both servers in inetd mode, one process per connection, on the test's own loopback port
  - [x] two `sshd` cases (ChaCha20 with a pin, AES-GCM with `known_hosts`) and three `vsftpd` cases
  - [x] green in WSL, after fixing the ChaCha20 padding it found
- [x] `.github/workflows/ci.yml`: the Linux job installs `openssh-server` and `vsftpd` and runs the
  interop test.
- [x] `fuzz/fuzz_targets/ssh_packet.rs:1`, `sftp_message.rs:1`, `ftp_reply.rs:1` and
  `ftp_listing.rs:1`, with seeds under `fuzz/seeds/`, registered in `fuzz/Cargo.toml` as
  `reply_head.rs` is.
  - [x] the four checks in `crates/nvs-fuzz-checks/src/`, replayed by its tests
  - [x] the three FTP parser bugs they found fixed, with regression seeds

### 9. connections are pooled per block, and nvs prints a server's host key for the operator to pin

**Split:** none, one session.

- [x] `crates/nvs-stdlib/src/file_transfer/pool.rs:1`: the pool under `file_transfer:<name>` with
  `[mail]`'s defaults, the checks before a connection is returned, and `pool = false`, modelled on
  `crates/nvs-stdlib/src/mail/pool.rs`.
- [x] Tests beside it, modelled on `mail/pool.rs:168`: reuse, a connection with an open handle closed
  and not returned, a reload that changes credentials starting a new pool, and two requests that never
  see each other's state. The check `pool` runs them.
- [x] `crates/nvs-cli/src`: a subcommand that connects to an SFTP block's host, prints each host key's
  type and `SHA256:` fingerprint and the `host_key = [...]` line to paste, and says to compare it with
  the provider's published fingerprint. It signs in to nothing. Its name follows the CLI's naming
  rules, which stage 1 records.
- [x] Its help text and a CLI test.

### 10. the feature proofs of every new member

**Split:** one writing subagent per class (`FileTransfer`, `FileTransfer-Connection`,
`FileTransfer-Entry`), side by side, none of them builds. Each gets the members' signatures and cards
from stage 3, § *Text an end user reads* in AGENTS.md, and `Core\Imap`'s proofs as the model
(`bun nv proofs --id 'Core\Imap::open'`). Every example runs against a `directory` block with its
`nvs.toml`, as `docs/examples/core/Imap/` does. The session builds and runs `bun nv proofs --comments`
over every new `.nvs` once they all end.

- [x] `Core\FileTransfer::open`: about.md, three examples (open a block, the same code over a
  directory in a test, a block the grant does not list), a bench, and
  `tests/hostile/core/FileTransfer/open/01-a-request-names-the-block.nvs`.
- [x] Each `Core\FileTransfer\Connection` member: about.md, three examples, a bench with its growth by
  file size or entry count, and one attack. The attacks include a path from a request that climbs out
  of the root, a file name with CR and LF, a listing that never ends, and a file larger than the
  request's memory read with `readBytes`.
- [x] Each `Core\FileTransfer\Entry` member: about.md, three examples, a bench and an attack, as
  `file-scan` writes `Core\IO\Entry`'s.
- [x] `bun nv proofs --owed --goal file-transfer` names only `perf` and `reviewed`, for the 25 new
  features and nothing else. Both move to stage 12 (*Standing decisions*, stage 10's choices).

### 11. the help, the reference and the website say how a program transfers files

- [x] `website/src/content/docs/guides/how-to-use/transferring-files.mdx:1`: a guide page beside
  `receiving-mail.mdx`: an SFTP block with a pinned host key, an FTPS block, the grant, uploading a
  report atomically, downloading new files from a partner's folder, and the same code against a
  directory in a test. It follows § *Text an end user reads*.
- [x] The configuration reference lists `[file_transfer.<name>]` and `[capabilities.file_transfer]`.
  An `Explore` subagent finds where `[imap.<name>]` is listed first.
- [x] `website/src/data/changes.json`: `new` `Core\FileTransfer`, `new` `Core\FileTransfer\Connection`,
  `new` `Core\FileTransfer\Entry`, `new` the `[file_transfer]` block, and `new` the host-key command.
- [x] Every handwritten website page that says Novis has no FTP or SFTP, or points to `Core\Process`
  for it, is reread and stamped (`bun nv site --stamp`). An `Explore` subagent lists them first.
  None says so. `website/src/data/roadmap.json`'s file-transfer theme leaves with the goal, as
  `site --check roadmap` keeps it in step with the chain.
- [x] `bun nv site --check stale` and `changes` are green.

### 12. the goal is verified once, and every failure is fixed

- [x] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over every page,
  `about.md` and card this goal wrote, and `bun nv site --check review` is green.
- [x] Once the review's fixes are in, `bun nv relink --build`, then `bun nv proofs --record-perf
  --nvs target/release/nvs.exe --only` the 25 features `bun nv proofs --owed --goal file-transfer`
  names, and the check `proofs` is green.
- [x] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Every stage is done, and the goal is closed for its `DONE`. *Standing decisions* records each
stage's choices.

- Session 1669's WIP is kept (f334a31714, 27f27f9da0): both rules are `shipped`.
- The last reds in `close` came from the debug-viewer work. The stamp (d16), the roadmap theme for
  `viewer-reaches-servers`, and the changes entry, newcomer review and questions (d17) are committed.
- `.agent-tmp/nvs-held-by-demo.exe` can be deleted once the old demo stops.
- The nightly run 46138941811: the `code_move_*`, Windows `serve.rs:80` and browser failures are
  the Backlog's other goals'. Its Windows hostile failure was
  `Imap-Folder/search/01-…limits.nvs` past 10 s in step 5. A directory search now stats each
  message once, not twice (528473d69e). If it is still slow there, step 5's 3000 searches are the
  next suspect. Miri was `cancelled`, not failed.
- `bun nv proofs --gate --goal file-transfer` owes nothing, and the perf figures are recorded
  after the last card changed (76262098d2).

**May go red at the next full gate**, none run here: the `permissions/01` example's `.out`, written
by hand for Unix and first run by Linux CI, and the fuzz workspace (`fuzz/`), not built here.

### Next

1. Claim `DONE`. If the sweep's `config` comes back void again, the viewer files another
   session edits changed while it ran; rerun it alone with `looper check --name config`. A red
   check comes back with its reasons. `looper check --name <id>` does not rewrite its log under
   `.looper/loops/main/checks/`, so `bun nv close --goal file-transfer` prints `close`'s reasons.

### Backlog

- A directory block's `IOError` messages name the absolute local path and the OS's own wording, and
  some add the hint "a relative path written in the source starts at the folder of the file", which
  is wrong for a path below a block's root (`nvs_runtime::capability::io_failure`). A directory
  block serves tests only; a fix belongs to whoever next changes `io_failure`.
- `directory.rs`'s `FileDownload::next` zeroes a fresh 64 KiB `Vec` per chunk, and one more for the
  read that finds the end. Reading into a buffer sized from the remaining length would do less work.
- On Windows a read-only file cannot be removed with `remove` (`DeleteFileW` refuses it); a program
  calls `setPermissions($p, 0o644)` first, which now works.
- CI run 46049375833's `code_move_*` failures belong to refactor-commands' move code
  (`crates/nvs-cli/src/code*`). Its Windows `live_edit` start timeout
  (`crates/nvs-test/src/serve.rs:80`) and the viewer's browser race
  (`viewer/test/runs.browser.test.ts`) are not this goal's either.
