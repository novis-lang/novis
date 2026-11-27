Settings for every outbound TLS (encrypted) connection: HTTP calls, mail, LDAP, databases and the
shared cache (`Core\Cache::shared()`).

`roots` is the list of trusted certificate authorities (CAs). When it is not set, Novis uses the
Mozilla set that ships with it. You can add your own CA to that set, or list only your own files.
A database, LDAP, mail or IMAP block can set its own `tls_ca_file`. That block then trusts only
that file. It does not use `roots`. `min_version` is the lowest TLS version allowed, `1.2` or `1.3`. The default is
`1.2`. `keylog` names a file that gets the secret session keys of each connection. A network tool can
then decrypt your own traffic. `keylog` is not allowed when `[mode] default` is `production`.

A program cannot change these settings.

When a certificate is signed by a CA that Novis does not trust, the error names the setting to
change. When a certificate is for another host, the error lists the names in the certificate.

**Good to know:** a running server applies a change when you save `nvs.toml`. If a file in `roots`
contains no certificate, the old settings stay in use. The server writes a warning to its log.
