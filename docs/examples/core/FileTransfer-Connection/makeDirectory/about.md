Creates a folder on the server. It also creates each folder above it that does not exist. A folder
that already exists is not an error, so you can call `makeDirectory` before each write.

SFTP sends `MKDIR`, and FTP and FTPS send `MKD`. `makeDirectory` first sends one command for the
whole path. When a folder above the last one is missing, that command fails. Then `makeDirectory`
creates each folder of the path in turn, starting nearest the block's `root`. A `directory` block
creates the folders inside its folder.

`makeDirectory` throws an `IOError` when a file exists at the path or at a folder above it. It also
throws an `IOError` when the server does not allow it or does not answer.

A path throws a `RuntimeError` when it starts with `/` or has a NUL, CR or LF character. A part of
the path between two `/` that is empty or `..` also throws. An empty path throws too, because the
folder of the block always exists. Then nothing is sent.

A `directory` block needs the `fs.write` capability for its folder. Without it, `makeDirectory`
throws a `RuntimeError`.
