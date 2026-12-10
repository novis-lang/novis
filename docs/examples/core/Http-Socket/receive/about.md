Waits for the next message from the server on a WebSocket connection your program opened, and
returns it.

The result is a `Core\Socket\Message`. A text message has its content in `text()`, and a binary
message has it in `bytes()`. The other of the two is `null`. Both are `tainted`, because the
content came from outside your program. `receive()` returns `null` when the conversation is over:
the server closed the connection, or your program called `close()`.

`receive()` waits, but not forever. `idle` and `maximumMessage` are options of
`Core\Http\Client::openSocket`. `idle` is the longest time the server may send nothing. After that
time, `receive()` throws a `TimeoutError`. `maximumMessage` is the largest message in bytes. A larger
message closes the connection, and `receive()` throws a `RuntimeError`.

**The examples below** read every message until the end, and tell text and binary messages apart.
The last one reads each request from a server and sends a reply with `send()`.
