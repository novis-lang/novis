Opens a WebSocket connection to another server.

A WebSocket is a connection that stays open, and both sides can send messages on it at any time. `send` and `sendBytes` write a message, `receive` returns the next message from the
other server, and `close` ends the connection. When the other server closes it, `receive` returns
`null`.

The URL must start with `ws://` or `wss://`. Any public host is allowed, unless `net.connect` in
`[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless `net.internal` in the same section lists it. If `net.internal` is
not set, loopback (`127.0.0.1`) is allowed from the command line and in development mode.

`idle` is how long the connection may stay quiet, `maximumDuration` is how long it may stay open, and
`maximumMessage` is the largest message in bytes.

**Good to know:** the connection is closed when the request, command or job that opened it ends.

**The examples below** run without a network, so every connection in them fails before it opens.
They show a refused address, the checks on the URL and the options, and a price feed with a
fallback.
