`Core\Test::answerSocket()` gives a test a fake WebSocket service. You give it a URL and a list of
messages. A socket your program opens to that URL with `Core\Http\Client::openSocket` receives the
messages in order. After the last message, `receive` returns `null`, because the service has closed
the connection.

A `string` is sent as a text message, and `bytes` as a binary message. The option `protocol` sets
the subprotocol: a name for the message format that both sides use, such as `prices.v2`. Your
program offers a list of names to `openSocket`, and `protocol` is the one the fake service chooses. `Core\Test::sentSocket` returns the
messages your program sent.

After the first call of `answerSocket`, `Core\Http\Client` makes no network connections, also not
for HTTP requests. A URL that ends in `*` matches every URL that starts with the text before it. An
exact URL wins, and then the longest prefix wins. A second call with the same URL replaces the first
service.

A test and a command-line program can call `answerSocket`. In server code, it throws a
`LogicError`. Server code is a request, a connection, a scheduled task or a queued job. There is one
exception: a request that a test sends with `Core\Test::request` may call it.

Code of a package can call it only under `nvs test`. A package here is code that has its own line in
the `[grants]` table of `package.toml`. That line says what the package may do.

**The examples below** show a service that sends messages, then which service is used when two
services match one URL, then a price feed client.
