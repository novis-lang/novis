Gives the message of the error that the last failed attempt of a job threw.

`Core\Queue::status($id)->lastError()` returns a `Core\Queue\AttemptError`, or `null` when no
attempt has failed yet. `message()` gives the text of that error, such as the reply of a mail
server. When the worker saves the error, it keeps the first 1024 characters of the message.

The result is a `tainted string`. Part of the text may come from outside your program: a server, a
file or a client. Write `tainted string` on the variable that keeps it. Before the text goes into a
page, pass it to `Core\Html::escape`. It cannot be the text of an SQL statement, but it can be a
bound parameter.

**In plain words:** treat the message like text a visitor typed into a form. It is safe to read and
to store. It is not safe to put into a page or a query as it is.

**The examples below** print why a job failed, show the message safely on a page, and build a short
note from the first line of a long message.
