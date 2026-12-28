Opens a WebSocket connection to another server.

A WebSocket is a connection that stays open, and both sides can send messages on it at any time. `send` and `sendBytes` write a message, `receive` returns the next message from the
other server, and `close` ends the connection. When the other server closes it, `receive` returns
`null`.

The URL must start with `ws://` or `wss://`. Any public host is allowed, unless the `connect` line
under `[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless the `internal` line in the same section lists it. If there is no
`internal` line, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

`idle` is how long the connection may stay quiet, `maximumDuration` is how long it may stay open, and
`maximumMessage` is the largest message in bytes.

**Good to know:** the connection is closed when the request, command or job that opened it ends.

The examples run without a network, so every connection in them fails before it opens.
