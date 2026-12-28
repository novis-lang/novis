Which certificates an outbound connection believes is the operator's decision and has no code-side
spelling at all. `[tls.client]` carries three keys, every one of them `System` class
(`rule:config/set-changes-only-listed-keys`) because they configure the one `ClientConfig` the process
shares (`rule:security/one-tls-client`):

| Key | Ships | Allows |
|---|---|---|
| `roots` | `["bundled"]` | Each entry is `"bundled"` — the compiled-in Mozilla set — or a PEM file. `["bundled", "/etc/novis/corp-ca.pem"]` adds a company CA; a list without `"bundled"` trusts only its files. Each file is resolved and trust-checked at boot exactly as `[db.<name>] tls_ca_file` is, and parsed by `nvs_host::tls` alone. |
| `min_version` | `"1.2"` | `"1.3"` raises the floor for every connection. There is nothing below `1.2` to write. |
| `keylog` | unset | A file every session's secrets are appended to in the `SSLKEYLOGFILE` format, so an operator can read their own traffic. **Refused at boot in `production`**, naming the key; in `development` the boot says it is on, every start. |

The block is every outbound client's, not HTTP's: `Core\Http\Client`, `Core\Mail` and each
`[mail.<name>]` block, `Core\Ldap::open` and each `[ldap.<name>]` block, `Core\Db::open` and each
`[db.<name>]` block over PostgreSQL, MySQL, MariaDB and SQL Server, each `[imap.<name>]` block, and
the shared cache over `rediss://`. Each of them reaches `NvsTls::over_policy`, which hands the
handshake this one configuration. A session with an option or a key of its own, or with a client
identity, is built for that connection, and `config_for` gives it this floor too, and these `roots`
where it names no CA. A user who looked for
a program-wide CA setting under LDAP did not find it under an HTTP name, which is why the block is
named for TLS.

A block's own `tls_ca_file` **replaces** `roots` for that block, never adds to it, as `anchors_from` in
`nvs_host::tls` argues; every `tls_ca_file` doc says its default is `[tls.client] roots`. A program's
own connection widens trust only through `rule:security/tls-trust-is-relaxed-only-under-a-host-grant`,
whose `tlsCa` option `Core\Http\Client`, `Core\Db::open` and `Core\Ldap::open` all take under the
`tls.anchors` grant.

A failed handshake says what happened, who can fix it and how, as
`rule:security/a-failed-tls-connection-names-its-fix` says, worded once in
`crates/nvs-stdlib/src/tls_fix.rs` for every client. Where the fix is a trust setting, the message
names this block's: a certificate from a CA this host does not trust names the block's `tls_ca_file`
and `[tls.client] roots`, a self-signed one names the block's `tls_pin` first, and no message names
`tls_verify`. It names `roots` alone where there is no block or the block has no CA file (the shared
cache, the mail token server and `nvs package`). A call that named its own CAs with `tlsCa` is told to
add the CA there, because `roots` does not apply to it. A certificate for another name names the
setting that holds the address, never a CA setting, because no CA fixes a name.

`1.2` as the shipped floor is the one place the client trades a stronger default for reach: a great many
corporate and payment endpoints still speak nothing else, and a client that cannot reach them is a client
a deployment replaces with `curl`. Raising the floor is one line, and `nvs config dump` says what it
currently is.

`keylog` is refused rather than warned about, because a file of live session secrets is not a
configuration mistake a warning improves — the process must not start with it. A program relaxes *its
own* call's verification only through `rule:security/tls-trust-is-relaxed-only-under-a-host-grant`, and
never through any of these three keys.

- **Memory:** per process, the `roots` files, parsed once beside or in place of the bundled set. A connection
  naming any TLS relaxation or a client identity builds its own client configuration and frees it with the
  connection, and so does a block with a `tls_ca_file` where `min_version` is `"1.3"`, so
  that cost is O(in-flight). A hint costs one check of the error, on a handshake that already failed.

**Declined:**
- **Keeping `[http.client.tls]` as a second name.** Pre-alpha, so it is an unknown key like any other.
