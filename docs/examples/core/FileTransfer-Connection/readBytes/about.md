Downloads a whole file from a server and returns its content as `tainted bytes`.

The content is `tainted` (data from outside your program), because the server sent it. Convert it
with `as string` to read it as text. A file that does not exist throws an `IOError`. A path with a
`..` part, or one that starts with `/`, throws a `RuntimeError` before anything is sent.

`readBytes` gets the size of the file first. When the file is larger than the memory the request
has left, it throws an `IOError` before it reads a byte. Use `readStream` for such a file. It reads
the file in small chunks.

This works the same way over SFTP, FTPS, FTP and a `directory` block (a folder on disk that replaces
the server). Every transfer over FTP and FTPS is binary, so the bytes are exactly the bytes on the
server.
