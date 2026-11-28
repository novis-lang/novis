Reads the size, the modified time, the permissions and the kind of one file or folder on a server.

It returns a `Core\FileTransfer\Entry`, the same class that `list` and `walk` give. `size()`,
`modifiedAt()` and `permissions()` are `null` when the server does not send that value. When nothing
exists at the path, `metadata` throws an `IOError`. Use `exists` when a missing file is a normal case.

On SFTP, a link gives its own entry, and `metadata` does not follow it to its target. On FTP and FTPS,
`metadata` uses `MLST` when the server supports it. Otherwise it lists the parent folder and gets the
size and the time with the `SIZE` and `MDTM` commands. A `directory` block (a folder on disk that
replaces the server) reads the file on disk.

**Good to know:** check the size with `metadata` before you download a large file. Then you can skip
it, or read it with `readStream`.
