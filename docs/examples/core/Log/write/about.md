Writes one log record with a level, a message, and the file and line that wrote it. Inside a web
request, the record also has the time and the request id. The values in `fields` are saved in the
record under the key `fields`. So a search for an order number finds every record about that order.

`[log] target` sets where records go. Without this setting, a server that runs as a service writes to
`logs/nvs.log` in its data folder. Every other program writes to standard error. A record is never part
of the program's output or of a web response. `[log] format` is `"json"` or `"text"`. The default is
`"json"` in production and `"text"` in development.

The message can contain text from outside, and that text cannot start a new record. A line break is
written as `\n` in JSON and as `␊` in the text format, so the message stays on one line.

A call with a `secret` value as the message, such as a password, does not compile.

**The examples below** write records with and without fields and show each kind of field value.
