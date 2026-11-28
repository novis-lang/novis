Opens a connection to a file server. The server and the sign-in are set in a `[file_transfer.<name>]`
block of `nvs.toml`, and your program passes only the name of the block.

The block for a server has `protocol`, which is `sftp`, `ftps` or `ftp`, and `host`. The name must
also be listed in `[capabilities.file_transfer] connect`. Otherwise `open` throws a `RuntimeError`.

A block can also be a `directory` block (a folder on disk that replaces the server, for tests and
local work). You write it as `directory = "partner"`. It also needs `[capabilities.fs] read` for the
folder, and `write` if your program changes files. The same calls work on a server and on a folder.
The examples on this page use such a block, so they run without a server.

**Good to know:** the connection closes when the request or the script ends. You do not close it
yourself.
