Downloads a whole file from a server and returns its content as `tainted bytes`.

The content is `tainted` (data from outside your program), because the server sent it. Convert it
with `as string` to read it as text. A file that does not exist throws an `IOError`.

The path is relative to the `root` folder of the `[file_transfer.<name>]` block in `nvs.toml`. If the
block has a `directory`, the path is relative to that folder. These paths throw a `RuntimeError`, and nothing is sent to the server:

- a path that starts with `/`
- a path with a `..` part, or with an empty part, such as `in//orders.csv`
- a path with a NUL, CR or LF character

Each request has a memory limit. `readBytes` first gets the size of the file. If the file does not fit
in the memory the request has left, `readBytes` throws an `IOError`. Without a correct size from the
server, it throws the error during the download. For a large file, use `readStream`, which reads
small chunks.

This works over SFTP, FTPS, FTP and a `directory` block (a folder on disk). Every transfer over FTP
and FTPS is binary, so the bytes are exactly the bytes on the server. An FTPS server must end the
download with the TLS message `close_notify`. Without it, `readBytes` throws an `IOError`.
