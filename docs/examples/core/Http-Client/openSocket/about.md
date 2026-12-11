Opens a WebSocket connection to another server.

A WebSocket is a connection that stays open, and both sides can send messages on it at any time. `send` and `sendBytes` write a message, `receive` returns the next message from the
other server, and `close` ends the connection. When the other server closes it, `receive` returns
`null`.

The URL must start with `ws://` or `wss://`. You can list the allowed hosts in the `net.connect`
setting under `[capabilities.net]` in `nvs.toml`. With a list, a host that is not in it throws a
`RuntimeError`. With no list, any public host is allowed. An address inside your own network
throws a `RuntimeError`. Your server program can connect to `127.0.0.1` only in development mode.

`idle` is how long the connection may stay quiet, `maximumDuration` is how long it may stay open, and
`maximumMessage` is the largest message in bytes.

**Good to know:** the connection is closed when the request, command or job that opened it ends.

**The examples below** run without a network, so every connection in them fails before it opens.
They show a refused address, the checks on the URL and the options, and a price feed with a
fallback.
