Sends a `DELETE` request to another server and returns its answer.

A `DELETE` request tells a server to remove something, for example an order or a webhook. The result
is a `Core\Http\Response`, and `status()` gives the status code the server sent. It is `204` or `200`
when the server removed the item, and `404` when the item was already gone.

The URL is checked before anything is sent. Any public host is allowed, unless `net.connect` in
`[capabilities.net]` in `nvs.toml` lists the allowed hosts. An address inside your own network
throws a `RuntimeError`, unless `net.internal` in the same section lists it. If `net.internal` is
not set, loopback (`127.0.0.1`) is allowed from the command line and in development mode.
Every request has a time limit, `deadline`. A `DELETE` can be sent again safely, so `retryAttempts`
may try it more than once.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent. They show one address that is not allowed, the two limits, and a job that removes a customer's webhooks.
