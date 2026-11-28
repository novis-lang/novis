Opens a connection to a file server. The server and the sign-in are set in a `[file_transfer.<name>]`
block of `nvs.toml`, and your program passes only the name of the block.

The block for a server has `protocol`, which is `sftp`, `ftps` or `ftp`, and `host`. The name of
the block must also be listed in `[capabilities.file_transfer] connect`.

A block can also be a `directory` block. It uses a folder on disk in place of a server. You use it
for tests and for work on your own computer. You write it as `directory = "partner"`. It also needs `[capabilities.fs] read` for the
folder, and `write` if your program changes files. The same calls work on a server and on a folder.
The examples on this page use such a block, so they run without a server.

`open` throws a `RuntimeError` in three cases: the name is not listed in `connect`, no block has
that name, or the block sets no `protocol` and no `directory`. It throws an `IOError` when the
server cannot be reached or does not accept the sign-in. It also throws an `IOError` when the folder
of a `directory` block does not exist.

**Good to know:** the connection closes when the request or the script ends. You do not close it
yourself.
