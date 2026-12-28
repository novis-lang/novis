Sends a `GET` request to another server and returns its answer.

A `GET` request reads something from a server, for example a page, a file or data from an API. The
result is a `Core\Http\Response`. `status()` gives the status code, and `text()` gives the body as a
string. The body comes from another server, so it is `tainted` until your program checks it.

The URL is checked before anything is sent. Any public host is allowed, unless `net.connect` in
`[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless `net.internal` in the same section lists it. If `net.internal` is
not set, loopback (`127.0.0.1`, this computer) is allowed from the command line and in development
mode.

`headers` sets the request headers. A header with a line break throws a `RuntimeError`. So does a
header name with a space or another character that HTTP does not allow in a name.

The client controls these headers itself: `Host`, `Content-Length`, `Transfer-Encoding`,
`Connection`, `Keep-Alive`, `Proxy-Connection`, `TE`, `Trailer`, `Upgrade` and `Accept-Encoding`. A
call that sets one of them throws a `RuntimeError`.

`deadline` is the time limit for the whole request. If you do not set it, the limit in `nvs.toml` is
used.

**Good to know:** the examples need no network, because every request in them throws an error before
anything is sent. The first example calls an address that is not allowed. The second sends a header with a
line break. In the third, a shop uses a saved exchange rate when it cannot reach the rate service.
