Sends a file as the body of a request, or as one field of a form upload, without loading the whole
file into memory first.

`Core\Http\Part::file` checks that the file exists and returns a part that contains the path. The
file is read while the request is being sent. You give the
part to `body`, or to one field of `multipart`. The other server sees the last part of the path as
the file name. The option `filename` changes it, and `contentType` sets the media type.

A program you start from the command line may send any file. On a server, a program may send the
files in its application folder, except `nvs.toml` and names that start with `.`. Any other path
needs the `fs.read` capability in `[capabilities.fs]` in `nvs.toml`. Without it, `Core\Http\Part::file`
throws a `RuntimeError`. If there is no file at the path, it throws an `IOError`.

In a form upload, a quote or a line break in a file name or a media type throws a `RuntimeError`.

**Good to know:** if the file changes before the request is sent, the new content is sent.
