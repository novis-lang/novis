Returns the plain text body of a received message, or `null` when the message has no plain text
part.

The text is decoded. Mail often encodes a body for sending, for example as base64 or
quoted-printable. `text()` returns normal text. When the message has several plain text parts,
`text()` returns the first one.

The sender wrote this text, so `text()` returns a `tainted string`. Tainted means that the value
comes from outside your program, so you must check or escape it before you use it. You can print
it, search it and split it. Before you put it on a page, escape it with `Core\Html::escape`.

Some messages have only an HTML body. Then `text()` returns `null`, and `html()` returns the body.

uuencode is an old way to write a file as text, from a `begin` line to an `end` line. Such a block
is removed from the text, and `attachments()` returns it as a file. For an Outlook `.msg` file, the
text is the plain text body that Outlook saved.

**The examples below** show the text of a reply, a message with HTML only, and a reply without its
quoted lines.
