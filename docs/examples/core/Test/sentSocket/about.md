`Core\Test::sentSocket()` returns every message your program sent over a fake WebSocket. You create
the fake service with `Core\Test::answerSocket`. The list is in the order the messages were sent,
and the first message comes first. Each item is a `Core\Socket\Message`.

For a text message, `text()` returns the text and `bytes()` returns `null`. For a binary message,
`bytes()` returns the bytes and `text()` returns `null`.

The list contains the messages of every fake WebSocket in the test. Reading it does not clear it.
Before your program sends anything, the list is empty.

Code of a package can call `sentSocket` only under `nvs test`. Otherwise it throws a `LogicError`. A
package here is code that has its own line in the `[grants]` table of `package.toml`. That line says
what the package may do.

**The examples below** show how to read the sent messages and how to count them. The last one tests
a chat client that joins a room.
