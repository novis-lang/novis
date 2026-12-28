`Core\Test::tlsSession()` builds a TLS session for a test. TLS is the encryption that an `https://`
connection uses. The result is a `Core\Http\TlsInfo`, the same object that
`Core\Http\Response::tls()` returns for a real connection. It has two real certificates: the
server's certificate, and the certificate that signed it.

Without options, you get a TLS 1.3 session for `example.com` with a certificate that was checked.
The options `version`, `cipher`, `verified`, `subject`, `issuer` and `expiry` change one value each.
For example, `subject: "CN=api.example.com"` sets the server that the certificate is for. An option
with a value that is not allowed throws a `LogicError`.

You can call `tlsSession` in a test and in a command-line program. In server code, it throws a
`LogicError`, except in a request that a test sends with `Core\Test::request`. A package (a
namespace with its own line in `[grants]` of `package.toml`) can call it only under `nvs test`. A
call through a callable, such as `var $make = Core\Test::tlsSession`, also works only under `nvs test`.

**The examples below** show the default session, and a fake reply that has a session. The last one
tests a client that accepts only TLS 1.3.
