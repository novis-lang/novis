Returns the files attached to a received message, and the images shown inside its HTML body.

Each file is a `Core\Mail\Attachment`, in the order of the message. `name()`, `type()` and `bytes()`
read its file name, its media type (such as `image/png`) and its content. A message with no files
gives an empty array.

Every file name and byte is tainted: it comes from outside your program. Novis does not allow a
tainted name in a file path, so your program chooses the name when it saves a file. A name such as
`../../etc/passwd` is shortened to `passwd`. When nothing is left, `name()` returns `null`.

Outlook sometimes packs the files of a mail into one file, `winmail.dat`. The array has the files
inside it instead. A mail inside a `.msg` file is a `.msg` attachment, and `parse` can read it. A
file written as uuencode (an old way to write a file as text) is an attachment too.

**Good to know:** you can pass a received attachment to `Core\Mail::send`. An attachment with no
name throws an error there.

**The examples below** show how to list the files, save a file, and forward a file.
