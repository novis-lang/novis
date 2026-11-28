Reads the size, the modified time, the permissions and the kind of one file or folder on a server.

It returns a `Core\FileTransfer\Entry`, the same class that `list` and `walk` give. `size()`,
`modifiedAt()` and `permissions()` are `null` when the server does not send that value. When nothing
exists at the path, `metadata` throws an `IOError`. Use `exists` when a missing file is a normal case.

A part of a path is the text between two `/`. A path throws a `RuntimeError` when it starts with
`/`, has an empty part or a `..` part, or has a NUL, CR or LF character. Then nothing is sent.

On SFTP, the entry of a link describes the link itself. It does not describe the file that the link
points to. On FTP and FTPS, `metadata` uses `MLST` when the server supports it. Otherwise it lists
the parent folder and gets the size and the time with the `SIZE` and `MDTM` commands. A `directory`
block uses a folder on disk in place of a server, and `metadata` reads the file on disk.

**Good to know:** check the size with `metadata` before you download a large file. When the file is
too large, your program can skip it. It can also read the file in parts with `readStream`.
