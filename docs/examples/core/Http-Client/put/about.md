Sends a `PUT` request to another server and returns its answer.

A `PUT` request sends a whole record to a server, and the server saves it at that URL. If a record
is already there, the new one replaces it. You give the record with one body option: `json`, `form`,
`body` or `multipart`. The result is a `Core\Http\Response`, and `status()` gives the status code.

The URL is checked before anything is sent. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

`retryAttempts` is how many times the request may be sent. A `PUT` request sent twice gives the same
result, so a retry needs no key. `retryBackoff` is the longest wait before the first retry. It
doubles for each later retry.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent.
