Creates a folder on the server. It also creates each folder above it that does not exist. A folder
that already exists is not an error, so you can call `makeDirectory` before each write.

How the folders are created depends on the kind of block:

- SFTP sends `MKDIR`, and FTP and FTPS send `MKD`. `makeDirectory` first sends one command for the
  whole path. That command fails when a folder above the last one is missing. Then `makeDirectory`
  creates each folder of the path in turn, starting with the folder nearest the block's `root`.
- A `directory` block creates the folders inside its folder.

`makeDirectory` throws an `IOError` when a file exists at the path, or at a folder above it. It also
throws an `IOError` when the server does not allow it, or does not answer.

The path is checked before anything is sent to the server. A part of a path is the text between
two `/`. A path throws a `RuntimeError` when it starts with `/`, has an empty part or a `..` part,
or has a NUL, CR or LF character. An empty path also throws a `RuntimeError`, because the folder of
the block always exists.

A `directory` block needs the `fs.write` capability for its folder. Without it, `makeDirectory`
throws a `RuntimeError`.
