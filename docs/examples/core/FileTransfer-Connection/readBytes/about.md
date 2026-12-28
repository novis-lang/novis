Downloads a whole file from a server and returns its content as `tainted bytes`.

The content is `tainted` (data from outside your program), because the server sent it. Convert it
with `as string` to read it as text. A file that does not exist throws an `IOError`.

The path is relative to the `root` folder of the `[file_transfer.<name>]` block in `nvs.toml`. A
block can also have a `directory` (a folder on disk that replaces the server). The path is then
relative to the `directory`.

A path that starts with `/` throws a `RuntimeError`, and nothing is sent to the server. So does a
path with an empty part, a `..` part, or a NUL, CR or LF character.

Each request has a memory limit. A file that does not fit in the memory the request has left throws
an `IOError`. For a large file, use `readStream`, which reads small chunks.

Every transfer over FTP and FTPS is binary, so the bytes are exactly the bytes on the server. An
FTPS server must end the download with the TLS message `close_notify`. Without it, `readBytes`
throws an `IOError`.
