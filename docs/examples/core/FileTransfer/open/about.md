Opens a connection to a file server. The server and the sign-in are set in a `[file_transfer.<name>]`
block of `nvs.toml`. Your program passes only the name of the block.

A server block has `host` and `protocol`. The protocol is `sftp` (over SSH), `ftps` (FTP with TLS)
or `ftp` (not encrypted). The name of the block must also be listed in
`[capabilities.file_transfer] connect`.

A `directory` block uses a folder on disk in place of a server, for tests and local work. You write
it as `directory = "partner"`. It also needs `[capabilities.fs] read` for the folder, and `write` if
your program changes files. The examples on this page use such a block.

`open` throws a `RuntimeError` in three cases:

- The name is not listed in `connect`.
- No block has that name.
- The block sets neither `protocol` nor `directory`.

It throws an `IOError` when the server
cannot be reached, when the sign-in fails, or when the folder does not exist. If a TLS connection
fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

When your program runs as a web server, one request can have at most 4,096 files, connections and
pipes open. The limit is lower where the operating system allows only a small number of open files.
If the request is at the limit, `open` throws an `IOError`.

The `timeout` of the block limits how long one operation waits for the server, including the sign-in.
The default is 30 seconds. `[file_transfer.<name>.pool] max` limits the open connections for each CPU
core, and its default is 4. When all of them are busy, `open` waits as long as `acquire` in the same
table allows, which is 5 seconds by default. Then it throws an `IOError`.

**Good to know:** the connection closes when the request or the script ends.
