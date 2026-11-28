Renames a file or a folder on the server. The new path can be in another folder, so `move` also
moves files between folders.

When a file already exists at the new path, `move` replaces it. SFTP does this in one step when the
server has the `posix-rename@openssh.com` extension. FTP and FTPS send `RNFR` and `RNTO`. Some
servers do not rename a file to a path where another file exists. On such a server, `move` first
deletes the file at the new path. Then it renames the file again.

A common use is to upload a file under a temporary name, then rename it. A partner who reads the
folder then sees only complete files. `write` already does this for you.

`move` throws an `IOError` when nothing exists at the old path, or when the folder of the new path
does not exist.

A part of a path is the text between two `/`. A path throws a `RuntimeError` when it starts with
`/`, has an empty part or a `..` part, or has a NUL, CR or LF character. Both paths are checked
before anything is sent.
