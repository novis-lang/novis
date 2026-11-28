Creates a folder on the server. It also creates each folder above it that does not exist. A folder
that already exists is not an error, so you can call `makeDirectory` before each write.

Each kind of block creates the folders in its own way:

- SFTP sends `MKDIR`, and FTP and FTPS send `MKD`. Both first try to create the whole path. When a
  folder above it is missing, they create each folder of the path in turn, from the top.
- A `directory` block creates the folders inside its folder.

`makeDirectory` throws an `IOError` when a file exists at the path, or at a folder above it. It also
throws an `IOError` when the server does not allow it, or does not answer.

The path is checked before anything is sent to the server. A path that starts with `/`, has a `..`
part, or has a CR or LF character throws a `RuntimeError`. An empty path also throws a
`RuntimeError`, because the folder of the block always exists.

A `directory` block needs the `fs.write` capability for its folder. Without it, `makeDirectory`
throws a `RuntimeError`.
