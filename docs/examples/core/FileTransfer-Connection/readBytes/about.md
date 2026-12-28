Downloads a whole file from a server and returns its content as `tainted bytes`.

The content is `tainted` (data from outside your program), because the server sent it. Convert it
with `as string` to read it as text. A file that does not exist throws an `IOError`.

The path throws a `RuntimeError` when it starts with `/`, or has an empty part or a `..` part. A
part is the text between two `/`. A NUL, CR or LF character in the path also throws a
`RuntimeError`. In these cases, nothing is sent to the server.

`readBytes` gets the size of the file first. Each request has a memory limit. When the file is
larger than the memory the request can still use under this limit, `readBytes` throws an `IOError`.
Some servers give no size or a wrong size. Then `readBytes` throws the error during the download. Use
`readStream` for such a file. It reads the file in small chunks.

This works the same way over SFTP, FTPS, FTP and a `directory` block (a folder on disk that replaces
the server). Every transfer over FTP and FTPS is binary, so the bytes are exactly the bytes on the
server.
