Turns a request into a WebSocket connection. A WebSocket connection stays open, so the client and
the server can send each other messages at any time.

The first argument is the code that handles the connection. It is the path of a file, or a static
method written `Chat::run`. The connection starts when the request ends. It runs in its own isolate (a separate copy of the
program that shares no memory with the request). `arguments:` copies values into it.

There are three more options. `spawn script`, which runs another file at the same time, has them too.
`limits:` sets lower limits, such as `{ memory: "8M" }`. `grants:` lists the capabilities (the
permissions from `nvs.toml`) the connection may use. It gets only the ones the request also has.
`on:` can only be `"here"`, so `on: "worker"` does not compile.

Only a request that asks for a WebSocket can be upgraded. Any other request throws a
`RuntimeError`, and so does a second call in the same request.

A browser sends your visitor's cookies with a WebSocket request, even from another website. So a
WebSocket request from another website gets the status `403`, and your program does not run. To
allow other websites, call `upgrade` in a method with a `#[Core\Route]` attribute. Write
`csrf: false` in the `#[Core\Access]` attribute of the same method.

**The examples below** open a connection that runs a file and show the error for a normal page
request. The last one opens a chat connection only for a signed-in user.
