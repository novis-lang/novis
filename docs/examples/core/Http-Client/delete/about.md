Sends a `DELETE` request to another server and returns its answer.

A `DELETE` request tells a server to remove something, for example an order or a webhook. The result
is a `Core\Http\Response`, and `status()` gives the status code the server sent. It is `204` or `200`
when the server removed the item, and `404` when the item was already gone.

The URL is checked before anything is sent. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

Every request has a time limit, `deadline`. `retryAttempts` is how many times the request may be
sent. A `DELETE` can be sent again safely, so it needs no other option.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent.
