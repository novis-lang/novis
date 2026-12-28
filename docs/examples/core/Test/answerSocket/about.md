`Core\Test::answerSocket()` creates a fake WebSocket service from a URL and a list of messages. A
socket your program opens to that URL with `Core\Http\Client::openSocket` receives the messages in
order. After the last message, `receive` returns `null`: the connection is closed.

A `string` is sent as a text message, and `bytes` as a binary message. `Core\Test::sentSocket`
returns the messages your program sent.

After the first call, `Core\Http\Client` makes no network connections. A socket or an HTTP request
to a URL with no fake service or reply throws a `LogicError`.

A URL that ends in `*` matches every URL that starts with the text before it. An exact URL wins, and
then the longest prefix wins. A second call with the same URL replaces the first service.

You can call `answerSocket` in a test and in a command-line program. In server code, it throws a
`LogicError`, except in a request that a test sends with `Core\Test::request`. A package (a
namespace with its own line in `[grants]` of `package.toml`) can call it only under `nvs test`.

**The examples below** show the messages, two services for one URL, and a price feed client.
