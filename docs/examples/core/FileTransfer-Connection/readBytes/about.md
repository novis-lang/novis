Downloads a whole file from a server and returns its content as `tainted bytes`.

The content is `tainted` (data from outside your program), because the server sent it. Convert it
with `as string` to read it as text. A file that does not exist throws an `IOError`.

The path is relative to the `root` folder of the `[file_transfer.<name>]` block in `nvs.toml`. If the
block has a `directory`, the path is relative to that folder. These paths throw a `RuntimeError`, and nothing is sent to the server:

- a path that starts with `/`
- a path with a `..` part, or with an empty part, such as `in//orders.csv`
- a path with a NUL, CR or LF character

Each request has a memory limit. `readBytes` first gets the size of the file. If the file does not fit
in the memory the request has left, `readBytes` throws an `IOError`. Some servers give no size or a wrong size. If the file is then too large, `readBytes`
throws the error during the download. Use `readStream` for a large file. It reads the file in small
chunks.

This works the same way over SFTP, FTPS, FTP and a `directory` block (a folder on disk that replaces
the server). Every transfer over FTP and FTPS is binary, so the bytes are exactly the bytes on the
server.
