`Core\Test::answerHttp()` gives a fixed reply to the web calls your program makes with
`Core\Http\Client`. You give it a URL, a status such as `200` or `404`, and the body of the reply.
Give the body with the option `json` or the option `body`, but not both.

After the first call to `answerHttp`, `Core\Http\Client` makes no network connections. A call to a
URL with no fixed reply throws a `LogicError`.

A URL that ends in `*` matches every URL that starts with the text before it. An exact URL wins, and
then the longest prefix wins. A second call with the same URL replaces the first reply.

You can call `answerHttp` in a test and in a command-line program. In server code, it throws a
`LogicError`, except in a request that a test sends with `Core\Test::request`. A package (a
namespace with its own line in `[grants]` of `package.toml`) can call it only under `nvs test`.

**The examples below** show a reply with JSON, and which reply is used when a URL matches two of
them. The last one tests a client that handles error statuses.
