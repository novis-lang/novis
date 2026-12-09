Gives the message of the error that the last failed attempt of a job threw.

A queued job is a piece of work that `Core\Queue::push` saves, to run later. A worker is the part of
the server that runs queued jobs. Each run of a job is an attempt.

`Core\Queue::status($id)->lastError()` returns a `Core\Queue\AttemptError`, or `null` when no
attempt has failed yet. `message()` gives the text of that error, such as the reply of a mail
server. The worker saves the first 1024 characters of the message. It replaces each control
character (an invisible character, such as a line break) with `�` (U+FFFD). So the message is one
line.

The result is a `tainted string`. A `tainted` value is text that your program has not checked yet.
Part of this text may come from a server, a file or a client. Declare the variable that keeps it as
`tainted string`. Before the text goes into a page, pass it to `Core\Html::escape`.

**The examples below** print why a job failed and show the message safely on a page. The last one
builds a short note from the first line of a long message.
