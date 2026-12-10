Opens a WebSocket connection to another server, so your program can send and receive messages while
the connection stays open.

A normal HTTP request gets one response, and then it is finished. A WebSocket is a connection that
stays open after it starts, and both sides can send messages on it at any time. `send`
and `sendBytes` write a message, `receive` returns the next message from the other server, and
`close` ends the connection. When the other server closes it, `receive` returns `null`.

The URL must start with `ws://` or `wss://`. The `net.connect` setting in `nvs.toml` is a list of
allowed hosts, under `[capabilities.net]`. Without that list, any public host is allowed. With it,
only the hosts in the list are allowed. An address inside your own network throws a `RuntimeError`.
The loopback address `127.0.0.1` is your own computer. A command-line program can use it. A server
can use it only in development mode.

`idle` is how long the connection may stay quiet, `maximumDuration` is how long it may stay open, and
`maximumMessage` is the largest message in bytes.

**Good to know:** the connection is closed when the request, command or job that opened it ends.

**The examples below** run without a network, so every connection in them fails before it opens.
They show a refused address, the checks on the URL and the options, and a price feed with a
fallback.
