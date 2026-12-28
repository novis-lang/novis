A `[file_transfer.<name>]` block is a whole remote folder: an SFTP server, an FTPS or anonymous FTP
server, or a local directory that replaces the server. A program names the block and nothing else:
`Core\FileTransfer::open('partner')` returns a `Core\FileTransfer\Connection`, and the block's
`protocol` says which transport that is, so the same code runs against a directory in a test and
against the partner's server in production (`rule:core-classes/net-one-api-three-transports`'s shape).
The block name is a `Qual::Sink`, so a `tainted` name does not compile, for `Core\Mail`'s reason: it
chooses between deployments. The roster places the class Native, as `Core\Imap` is, over the runtime's
own reactor and its one TLS client (`rule:security/one-tls-client`).

**The block**, in `[imap.<name>]`'s shape, every key checked at boot as an `E0601` settings error:
`protocol` (`sftp`, `ftps` or `ftp`; unset with `directory` set, the block is a directory); `host` and
`port` (22 for `sftp`, 21 for `ftps` and `ftp`, 990 for `ftps` with `tls = "implicit"`); `tls`, FTPS
only (`explicit`, the default, which is `AUTH TLS`, or `implicit`). There is no `tls = "none"`:
`protocol = "ftp"` is plain FTP, and a second spelling for it is what `rule:core-api/shape-rules` R17
forbids. `user` (unset on FTP and FTPS, the sign-in is `anonymous`; required on SFTP); `password` or
`password_file`, read as `[imap]` reads a secret; `key_file`, SFTP only, an OpenSSH or PKCS#8 private
key whose PEM label is checked at boot (an encrypted PKCS#8 key is refused there, with the
`ssh-keygen -p` that rewrites it as an encrypted OpenSSH key), and its `key_passphrase` or `key_passphrase_file`, a secret
pair as every credential is; `host_key`, SFTP only, one `SHA256:` fingerprint or a list, or
`known_hosts_file` instead, read at boot by `nvs_config::file_transfer::known_hosts_for` and refused
when it has no usable line for the host (patterns, `!` negation, `[host]:port` and hashed lines are
OpenSSH's; an `@revoked` key is never trusted; an `@cert-authority` line and an unsupported key type
are skipped); `tls_ca_file`, FTPS only,
which replaces the trust anchors for the block; `tls_pin`, `tls_verify_host`, `tls_verify` and
`tls_min_version`, FTPS only, each under its `[capabilities.tls]` grant
(`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`), applied to the control and the data
connections alike; `root`, the remote folder every path is relative to (unset, the login folder);
`directory`, made absolute against the file that wrote it; `timeout`, the idle time per operation; and
`pool` with `[mail.<name>]`'s pool bounds.

**What fails at boot**, each with a message naming the key:

- an `sftp` block with neither `host_key` nor `known_hosts_file`. There is no trust on first use: the
  first connection that trusts the key it sees is the one an attacker in the middle answers;
- `protocol = "ftp"` beside a `password` or `password_file`, `rule:core-classes/mail-transport`'s rule
  for SMTP. Plain FTP is allowed for an anonymous sign-in only, so no password crosses the network in
  clear text, and the message names FTPS and SFTP;
- an `sftp` block with no `user`, or with neither a password nor a `key_file`, and a passphrase with
  no `key_file`;
- a password with no `user`, a `root` that is empty or has a `..` part, a NUL, a CR or an LF, and a
  zero `timeout`;
- an SFTP key, `host_key` or `known_hosts_file` on an FTP or FTPS block, `tls` or `tls_ca_file` on an
  SFTP or plain FTP block, a TLS relaxation on a block that is not FTPS, and `host_key` beside
  `known_hosts_file`, since each would be read and never used;
- `directory` beside any key a connection reads. A block with no key at all boots, so the shipped
  default file can show one, and `open` throws for it.

**The grant.** `[capabilities.file_transfer] connect = ["partner"]` lists the blocks a program may
open, as `[capabilities.imap] connect` does. The host is the operator's, written in the block, so it is
not judged by `rule:security/net-address-policy`, exactly as an `[imap]` host is not. A directory
block needs `fs.read` for its folder when it opens and `fs.write` before each change.

**The connection.** The members take `Core\IO`'s names, so a programmer who knows one knows the other.
Every path is a `Qual::Sink`, as every `Core\IO` path is. It is a plain classified string and not a
local path parameter, so a relative string literal is not made absolute against the script's folder:
a path names a place below the block's root on the server.

- `list(string $folder = ''): Core\FileTransfer\Listing` gives one `Entry` per item, in the server's
  order. The whole listing is read at the call. An item named `.` or `..`, or whose name is empty or
  has a `/`, is left out here and in `walk`, so a server's name never leads out of its folder.
- `walk(string $folder = ''): Core\FileTransfer\Walk` gives every entry below the folder, depth-first,
  siblings in name order, one folder read per step, as `rule:core-classes/io-walk-reads-while-the-loop-runs`
  says of `Core\IO::walk`. A link is reported and never followed.
- `exists(string $path): bool`, and `metadata(string $path): Core\FileTransfer\Entry`, which throws
  `IOError` for a path that does not exist.
- `readBytes(string $path): tainted bytes` asks the server for the size first, and a file larger than
  the request's remaining memory is an `IOError` before a byte is read, as `Core\Imap`'s `fetch` is.
- `readStream(string $path, uint $offset = 0): Core\Bytes::Chunks` gives tainted chunks of at most
  64 KiB from `$offset`, so a cut-off download resumes.
- `write(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content, bool $atomic = true): uint`
  takes every source `rule:core-api/a-member-takes-the-source-the-program-holds` names and returns the
  bytes written. With `$atomic`, it writes `<name>.<16 hex>.part` in the same folder and renames it over
  `$path` once the last byte is acknowledged, so a partner polling the folder never reads half a file;
  a failed write removes the part file. `$atomic = false` writes `$path` directly, for a server that
  forbids renames.
- `append(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content): uint` writes at the end, so a
  cut-off upload resumes after `metadata($path)->size()`.
- `move(string $from, string $to): void` replaces `$to`: SFTP uses `posix-rename@openssh.com` where
  offered, else removes `$to` first; FTP uses `RNFR` and `RNTO`.
- `remove`, `makeDirectory` and `removeDirectory`, each `(string $path): void`, behave as `Core\IO`'s
  members of the same name do: `makeDirectory` makes every missing folder above the path, and a
  folder already there is not an error; `removeDirectory` deletes an empty folder only, so one wrong
  argument cannot delete a tree.
- `setPermissions(string $path, uint $mode): void` (SFTP `SETSTAT`, FTP `SITE CHMOD`) and
  `setModifiedAt(string $path, Core\Time\Instant $at): void` (SFTP `SETSTAT`, FTP `MFMT`). A server
  without the command throws `IOError` naming it.
- `close(): void` ends the connection early; otherwise it ends with its request or run.

**`Core\FileTransfer\Entry`** has `path()`, `relativePath()`, `name()`, `isFile()`, `isDirectory()`
and `isLink()` with `Core\IO\Entry`'s meaning, and `size(): ?uint`, `modifiedAt():
?Core\Time\Instant` and `permissions(): ?uint`. A remote listing already carries those three (MLSD
facts, SFTP attributes), so they cost nothing extra; each is `null` when the server does not send it.
Every string is `tainted`, because the server chose it.

**Paths are judged before they are joined** (`rule:security/writes-open-beneath-a-handle`'s order).
Each path is split on `/`, and a part that is `..`, empty, or holds NUL, CR or LF is a `RuntimeError`
before a byte is sent; an absolute path is too, since every path is relative to `root`. So is a path
over 4,096 bytes, Linux's `PATH_MAX`, because every later step and every error copies the path. CR and LF
matter most on FTP, where a file name is part of a command line and `a\r\nDELE b` would be a second
command. The judged path is joined to `root` on the client. A symbolic link inside `root` on the server
is the server's own access control, and the client does not resolve it.

**FTP** is written by hand, as SMTP is: `FEAT` once after sign-in, then `OPTS UTF8 ON` where offered.
`explicit` sends `AUTH TLS`, `PBSZ 0` and `PROT P`; `implicit` is TLS from the first byte; both are
verified, and a data connection is never `PROT C`. Every data connection resumes the control
connection's TLS session, because vsftpd's `require_ssl_reuse` and FileZilla Server refuse one that
does not; that is a per-connection resumption store in this caller's rustls config. **A TLS data connection
ends with `close_notify`**, and a download or a listing that ends without it throws `IOError`: FTP
sends no length, anyone on the network can end a TCP connection early, and the server's `226` says
what it sent and not what arrived. An upload needs none from the server, because the last reply says
what the server received. Passive mode only,
`EPSV` first, then `PASV`. **The address a `PASV` reply names is ignored**: the data connection goes to
the control connection's peer address with the reply's port, because a server that names another
address is how FTP bounce and server-side request forgery work, and curl does the same. Listings use
`MLSD` and `MLST` where `FEAT` names them, else `LIST` in the Unix `ls -l` form and the DOS form, and a
line in neither is skipped and counted. `SIZE` and `MDTM` fill `metadata` without `MLST`, `REST`
resumes `readStream` and `APPE` is `append`. Every transfer is `TYPE I`, sent once after the sign-in,
because no command the backend sends changes the type. A call made while a download is unfinished ends
that download: the control connection is opened and signed in again for the call, and the old
download's next read throws `IOError` naming the cause; a download or upload dropped before its end
does the same. `metadata` without `MLST` lists the parent folder and adds `SIZE` and `MDTM` for a file.
`setModifiedAt` needs `MFMT` in `FEAT` (vsftpd has none), and otherwise throws `IOError` naming it.
`move` over an existing file that `RNTO` refuses sends `DELE` and the rename once more. A path that
starts with `-` is sent as `./-…`, so a server does not read it as a `LIST` option.

**SFTP** runs over the SSH client of `rule:core-classes/ssh-client`, on the runtime's own TCP stream
(`crates/nvs-stdlib/src/file_transfer/sftp.rs`). A judged path is joined to `root` and sent whole;
with no `root` it is relative to the sign-in folder, and the root itself is `.`. `metadata` uses
`LSTAT`, so a link is reported and never followed. Calls share the connection: a call during a
download does not end it. A download or upload dropped before its end sends `CLOSE` for its handle,
and the replies still on their way are read and discarded. A failed connection is opened again by the
next call, and a transfer begun on the old one throws `IOError`. `move` without
`posix-rename@openssh.com` sends `RENAME`, and when that fails over a file, `REMOVE` and the rename
once more. `setModifiedAt` sets the access time to the same instant, since `SETSTAT` sets both. The
key file and `known_hosts_file` are read again for each new connection. The request's deadline is
checked before each step of a transfer.

**Bounds**, each a named constant with its reason, none an `nvs.toml` key: an FTP reply line at most
8 KiB, a multi-line reply at most 1 MiB and 4,096 lines, and a listing line at most 64 KiB; an SSH packet and an SFTP
message at most 256 KiB, OpenSSH's own maximum; the SSH version line and banner at most 64 KiB, as
`Core\Imap`'s greeting is; a `walk` at most 64 folders deep. A listing has no bound of its own. Its
items are checked against the request's memory limit while they arrive, and past it the request ends
with that limit's `FATAL`.

**Pipelining.** An SFTP read or write keeps up to 64 requests of 32 KiB in flight, as OpenSSH's `sftp`
does, so a transfer over a 50 ms link is not one round trip per 32 KiB. A wait counts as a round trip
when its reply belongs to a request sent after the previous counted wait began; a 16 MiB upload and
download each wait 9 times against the test server, under the bound of 16 MiB / (64 × 32 KiB) + 2.
A short read drops the reads after it, and reading goes on from where it stopped.

**Interop.** `crates/nvs-cli/tests/file_transfer_interop.rs` runs one program over every member
against OpenSSH's `sshd` and against `vsftpd` over explicit FTPS, implicit FTPS and anonymous FTP,
on Linux, where CI installs both. Each server runs unprivileged, one process per connection on a
loopback port the test owns. An unprivileged server cannot check a local password, so `sshd` signs in
with keys and `vsftpd` with `anonymous`; the password sign-ins are the in-process servers' cases.
vsftpd refuses `SITE CHMOD` to an anonymous user and has no `MFMT`, so there `setPermissions` and
`setModifiedAt` throw `IOError`.

**The pool.** Signing in to SFTP or FTPS costs several round trips and a key exchange, so a block's
connections are kept in `nvs_runtime::pool` under `file_transfer:<name>`, with `[mail.<name>]`'s
defaults; `pool = false` opens one per `open`, and a `directory` block is never pooled. **Request
isolation comes first:** a connection returns to the pool only when no download or upload holds it,
with no unfinished FTP data connection, no unread FTP reply and no SFTP request waiting on a reply
except a `CLOSE` already sent, and one that fails any of these is closed. A request that still holds
a download when it ends closes its connection. The reset runs at acquire, as
`rule:security/db-pool-reset-is-a-boundary` says, because a release does no I/O: FTP sends `TYPE I`
again, and SFTP reads the replies of the `CLOSE`s the last request sent, drops every reply nobody took,
and sends `SSH_FXP_STAT` of `.`. Either is one round trip, and a connection that fails it is closed and
a new one opened. FTP never sends `CWD`, since every path is sent whole, so no folder survives into the
next request. The key is scoped to the configuration generation, as a `[db]` block's is, so a reload
that changes a block starts a new pool; the block alone decides its TLS policy, so the key needs no
policy hash. A kept SFTP connection keeps the host key it checked until the pool's `lifetime` retires
it, even when `known_hosts_file` changed; a reload retires it at once. `crates/nvs-stdlib/src/file_transfer/pool.rs`.

What it spends: per transfer in progress, up to 2 MiB of SFTP pipeline buffers, or one 64 KiB block on
FTP, charged to the request's memory ceiling and freed when the transfer ends. Per connection, two SSH
packet buffers of 256 KiB and the cipher state, or an FTP line buffer and, on FTPS, two rustls
connections. Measured on FTPS: about 28 KiB per signed-in connection, and about 100 KiB per download
holding one 64 KiB chunk, its data connection's TLS session included. Measured on SFTP: about 36 KiB
per signed-in connection, and at most about 196 KiB per download on loopback, bounded by the
2 MiB pipeline on a slower link. Between requests, at most the pool's `idle` connections per block per core. An app that
opens no block pays nothing.

**Declined:**
- **Plain FTP with a password.** It sends the password in clear text. Anonymous plain FTP is allowed.
- **A `SIZE` check in place of `close_notify`.** A listing has no size, a file may grow while it is
  read, and `SIZE` is optional. It costs a program every download from a server that never sends
  `close_notify`, and uploads to that server still work.
- **Active-mode FTP (`PORT`, `EPRT`).** The server would connect in to the program, which needs an open
  inbound port and breaks behind NAT. Passive mode reaches every server a web host can reach.
- **ASCII transfer mode.** Changing line endings corrupts binary files, and a program converts text
  itself.
- **FXP and a remote `copy`.** SFTP v3 and FTP have no portable copy command.
- **SCP and commands over SSH.** The client opens the `sftp` subsystem and nothing else: no `exec`,
  shell, port forwarding or agent forwarding. `Core\Process` runs a real `ssh` for the rest, and
  OpenSSH itself deprecates SCP.
- **An SSH agent.** A key comes from a secret file only (`rule:security/secret-has-no-ambient-source`).
- **Trust on first use.** `nvs config host-key <host> [--port <n>]` prints the `SHA256:` fingerprint of
  each host key the server has, one connection per key type, and the `host_key = [...]` line to paste,
  and says to compare each with the provider's published fingerprint. It signs in to nothing. It takes
  the host and not a block name, because an `sftp` block without a pin does not boot
  (`crates/nvs-cli/src/host_key.rs`).
- **FTPS client certificates, SOCKS and HTTP CONNECT proxies, and FTP over HTTP.** Nobody has asked
  for one; each is additive later, and no block key is reserved for it.
- **A `Core\Storage` disk on a remote server.** `rule:programs/framework-core-half` keeps remote
  backends out of `Core\Storage`; a program that wants both writes to the connection.
- **A new limit key.** Every bound above is a constant.
