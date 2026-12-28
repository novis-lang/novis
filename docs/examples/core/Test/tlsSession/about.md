`Core\Test::tlsSession()` builds a TLS session for a test. TLS is the encryption that an `https://`
connection uses. The result is a `Core\Http\TlsInfo`, the same object that
`Core\Http\Response::tls()` returns for a real connection. It has a real certificate chain with two
certificates: the server's certificate, and the certificate that signed it.

Every option has a default. `tlsSession()` without options gives a TLS 1.3 session for `example.com`
with a certificate that was checked. These are the options:

- `version` is `TLSv1.3` or `TLSv1.2`.
- `cipher` is the name of the cipher suite: the set of methods that encrypt the connection.
- `verified` is what `isVerified()` returns: `true` if the certificate was checked.
- `subject` names the server that the certificate is for.
- `issuer` names the organization that signed the certificate.
- `expiry` is the date when the certificate stops being valid.

`subject` and `issuer` are written as `KEY=value` pairs, such as `CN=api.example.com, O=Shop`. These
are the keys:

| Key | Meaning |
|---|---|
| `CN` | common name: for a server, usually its host name |
| `O` | organization |
| `OU` | organizational unit, such as a department |
| `C` | country, as a code of two letters |
| `ST` | state or province |
| `L` | locality, such as a city |

An option with a value that is not allowed throws a `LogicError`.

You can call `tlsSession` in a test and in a command-line program. In server code, it throws a
`LogicError`. Server code is a request, a connection, a scheduled task or a queued job. There is one
exception: a request that a test sends with `Core\Test::request` may call it.

Code of a package can call it only under `nvs test`. A package here is code that has its own line in
the `[grants]` table of `package.toml`. The same limit applies when you pass `Core\Test::tlsSession` as a
callable.

**The examples below** show the default session, and a fake HTTP reply from `Core\Test::answerHttp` that has a session. The last
one tests a client that accepts only TLS 1.3.
