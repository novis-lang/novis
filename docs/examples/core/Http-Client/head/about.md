Sends a `HEAD` request to another server and returns its status and headers.

A `HEAD` request is the same as a `GET` request, but the server sends no body. You use it
to learn whether a page or a file exists, or how large a file is, without downloading it. The result
is a `Core\Http\Response`: `status()` gives the status code, `header()` gives one header, and the
body is always empty.

The URL is checked before anything is sent. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.
`connectTimeout` limits the wait for the connection, and `deadline` limits the whole request.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent. They show one address that is not allowed, the time limit for connecting, and a link checker for a blog.
