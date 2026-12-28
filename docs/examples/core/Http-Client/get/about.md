Sends a `GET` request to another server and returns its answer.

A `GET` request reads something from a server, for example a page or a file. The
result is a `Core\Http\Response`. `status()` gives the status code, and `text()` gives the body as a
string. The body comes from another server, so it is `tainted` until your program checks it.

The URL is checked before anything is sent. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

`headers` sets the request headers. A header with a line break throws a `RuntimeError`. So does a
header that the client controls itself, such as `Host`.

`deadline` is the time limit for the whole request. A body larger than 8 MiB throws a `RuntimeError`.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent.
