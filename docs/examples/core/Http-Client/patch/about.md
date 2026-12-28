Sends a `PATCH` request to another server to change part of a record, and returns its answer.

A `PATCH` request sends only the fields that change, for example the new status of an order. You
usually send them as JSON with the `json` option. The result is a `Core\Http\Response`, and
`status()` gives the status code the server sent.

The URL is checked before anything is sent. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

A `PATCH` that is sent twice can change the record twice. So when you set `retryAttempts`, you must
also set `retryIdempotencyKey`, or the program does not compile. The key is the same on every
attempt, so the server can see that a request is a repeat.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent.
