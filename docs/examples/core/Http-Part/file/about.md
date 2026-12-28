Sends a file as the body of a request, or as one field of a form upload, without loading the whole
file into memory first.

`Core\Http\Part::file` does not read the file. It checks that the file exists and returns a part
that contains the path. The file is read while the request is being sent, so a large upload uses
little memory. You give the part to `body`, or to one field of `multipart`. The other server sees
the last part of the path as the file name, and `filename` changes it. `contentType` sets the media
type.

A program you start from the command line may send any file. On a server, a program may send the
files in its application folder, except `nvs.toml` and names that start with `.`. Any other path
needs the `fs.read` capability in `[capabilities.fs]` in `nvs.toml`. Without it, `Core\Http\Part::file`
throws a `RuntimeError`, before you send the request. If there is no file at the path, it throws an
`IOError`.

In a form upload, a file name or a media type may not contain a quote or a control character, such as
a line break. If it does, the request throws a `RuntimeError` before anything is sent.

**Good to know:** the file is read when the request is sent. If the file changes before that, the
new content is sent.
