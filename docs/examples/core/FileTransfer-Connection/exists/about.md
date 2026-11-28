Checks whether a file, a folder or a link exists at a path on a server, and returns `true` or `false`.

The path is relative to the block's `root`, such as `inbox/orders.csv`. A path that is not there
returns `false`, and no error is thrown. A path with a `..` part, one that starts with `/`, or one
with a NUL, CR or LF character throws a `RuntimeError` before anything is sent.

On SFTP, `exists` reads the attributes of the path, and a link counts even when its target is
missing. On FTP and FTPS it uses `MLST` when the server supports it. Otherwise it lists the parent
folder. A `directory` block (a folder on disk that replaces the server) checks that folder.

**Good to know:** a file can appear or disappear right after the check. A program that reads the
file next should still catch the `IOError` that `readBytes` throws for a missing file.
