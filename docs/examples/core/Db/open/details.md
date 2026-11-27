The connection to a server is encrypted, and the server's certificate is checked. Four settings
change that check, as they do for `Core\Http\Client`. `tlsCa` trusts the PEM certificates you give.
`tlsPin` accepts a server whose public key has one of the hashes you give. `tlsVerifyHost: false`
does not check the host name. `tlsVerify: false` checks nothing. Each one works only for a host in
its `[capabilities.tls]` list. Otherwise it throws a `LogicError` before anything is sent.

`tlsVerify: false` is still encrypted, but another machine on the network can pretend to be the
server. It can then read every query and row. With SQL Server, it can also read the password. Give
the server a real certificate, and use `tlsCa` for a private one.
