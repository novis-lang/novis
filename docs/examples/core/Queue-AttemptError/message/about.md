Gives the message of the error that the last failed attempt of a job threw.

`Core\Queue::status($id)->lastError()` returns a `Core\Queue\AttemptError`, or `null` when no
attempt has failed yet. `message()` gives the text of that error, such as the reply of a mail
server. A worker (the part of the server that runs queued jobs) saves the error with the first 1024
characters of the message. Each control character (an invisible character, such as a line break) is
replaced with `�`, so the message is one line.

The result is a `tainted string`. Part of the text may come from outside your program: a server, a
file or a client. Declare the variable that keeps it as `tainted string`. Before the text goes into
a page, pass it to `Core\Html::escape`. The message cannot be the text of an SQL statement. It can
be a bound parameter: a value passed beside the SQL text, in the place of a `?`.

**In plain words:** treat the message like text a visitor typed into a form.

**The examples below** print why a job failed and show the message safely on a page. The last one
builds a short note from the first line of a long message.
