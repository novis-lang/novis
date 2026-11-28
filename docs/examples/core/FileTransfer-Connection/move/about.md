Renames a file or a folder on the server. The new path can be in another folder, so `move` also
moves files between folders.

When a file already exists at the new path, `move` replaces it. SFTP does this in one step when the
server has the `posix-rename@openssh.com` extension. FTP and FTPS send `RNFR` and `RNTO`. When a
server does not allow the rename over a file, `move` deletes that file and renames again.

A common use is to upload a file under a temporary name, then rename it. A partner who checks the
folder then never reads a file that is not complete. `write` already does this for you.

`move` throws an `IOError` when nothing exists at the old path, or when the folder of the new path
does not exist. A path that starts with `/`, or has a `..` part, a CR or an LF, throws a
`RuntimeError`. Both paths are checked before anything is sent.
