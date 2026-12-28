Opens a connection to a file server. The server and the sign-in are set in a `[file_transfer.<name>]`
block of `nvs.toml`. Your program passes only the name of the block.

For a server, the block has a `host` and a `protocol`: `sftp` (over SSH), `ftps` (FTP with TLS) or
`ftp` (not encrypted).

For tests and local work, a block can use a folder on disk and no server. It then has only a line
such as `directory = "partner"`. The program needs `[capabilities.fs] read` for the folder, and also
`write` to change files.

`open` throws a `RuntimeError` when no block has the name, or when `[capabilities.file_transfer]
connect` does not list it.

It throws an `IOError` when the server cannot be reached, the sign-in fails or the folder does not
exist. If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

`[file_transfer.<name>.pool] max` limits the open connections for each CPU core. The default is 4.
When all are busy, `open` waits, by default for 5 seconds. Then it throws an `IOError`.

**Good to know:** the connection closes when the request or the script ends.
