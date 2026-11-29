Opens a connection to a file server. The server and the sign-in are set in a `[file_transfer.<name>]`
block of `nvs.toml`. Your program passes only the name of the block.

A server block has `protocol`, which is `sftp`, `ftps` or `ftp`, and `host`. The name of the block
must also be listed in `[capabilities.file_transfer] connect`.

A `directory` block uses a folder on disk in place of a server. You use it for tests and for work on
your own computer. You write it as `directory = "partner"`. It also needs `[capabilities.fs] read`
for the folder, and `write` if your program changes files. The examples on this page use such a
block, so they run without a server.

`open` throws a `RuntimeError` when the name is not listed in `connect`, when no block has that
name, or when the block sets no `protocol` and no `directory`. It throws an `IOError` when the
server cannot be reached, when the sign-in fails, or when the folder of a `directory` block does
not exist. If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

**Good to know:** the connection closes when the request or the script ends.
