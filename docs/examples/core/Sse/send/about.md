Sends one event to the client on an event stream. An event stream is a response that stays open, so
the server can send the browser new data at any time.

The first argument is the data of the event. A string is sent as it is. Any other value, such as an
array or a number, is converted to JSON first. Each line of the data becomes its own `data:` line, and
an empty line ends the event.

Two optional arguments go with the data. `event` is a name: the browser runs the listener added for
that name, and without a name it runs `onmessage`. `id` is sent back by the browser in the
`Last-Event-ID` header when it reconnects, so the server can continue from there.

A name or an id with a line break or a NUL byte throws a `LogicError`, and so does empty data. Nothing
is sent in that case.

Inside `Core\Out::capture`, and in a script that `spawn script` started, the event is not sent to the
client. The text of the event is added to the captured output, or to the output of the script. Your
program can put that output in a page, so HTML characters in the event are escaped: `<` becomes
`&lt;`.

**The examples below** send a text, send an array as JSON under a name, and send a shop's new orders
with ids.
