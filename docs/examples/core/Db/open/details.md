The connection to a server is encrypted, and the server's certificate is checked. Four settings
change that check. `Core\Http\Client` has the same four settings.

- `tlsCa` trusts the PEM certificates you give. PEM is the text format of a certificate file.
- `tlsPin` accepts a server whose public key has one of the `sha256//` hashes you give.
- `tlsVerifyHost: false` checks the certificate, but not the host name in it.
- `tlsVerify: false` checks nothing.

Each setting needs a capability (a permission) for the host, under `[capabilities.tls]` in
`nvs.toml`. `tlsCa` needs `anchors`, `tlsPin` needs `pin`, `tlsVerifyHost` needs `any_name`, and
`tlsVerify` needs `insecure`. Without it, the call throws a `LogicError`, and nothing is sent.

With `tlsVerify: false`, the connection is still encrypted, but another machine on the network can
pretend to be the server. It can then read every query and row. With SQL Server, it can also read the password. Give
the server a real certificate, and use `tlsCa` for a private one.
