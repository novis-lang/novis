Returns the files attached to a received message. The images shown inside its HTML body are
attachments too, so they are in the result.

Each file is a `Core\Mail\Attachment`, in the order of the message. `name()`, `type()` and `bytes()`
read its file name, its media type (such as `image/png`) and its content. The plain text and HTML
bodies are not in the array. A message with no files gives an empty array.

The sender chose every file name and every byte, so all of them are tainted. Tainted means that the
value comes from outside your program, so you must check or escape it before you use it. Novis does
not allow a tainted name in a file path. When your program saves a file, it chooses the file name.

A name with a folder in it, such as `../../etc/passwd`, is shortened to its last part, `passwd`.
When nothing is left, `name()` returns `null`.

Outlook sometimes packs the files of a mail into one file, `winmail.dat`. That file is not in the
array. The files inside it are in its place. An Outlook `.msg` file can contain another mail. That
mail is an attachment of type `application/vnd.ms-outlook`, and `parse` can read its bytes. A file
written as uuencode in the text, an old way to write a file as text, is an attachment too.

**Good to know:** you can pass a received attachment to `Core\Mail::send`. An attachment with no
name throws an error there.

**The examples below** show how to list the files, save a file, and forward a file.
