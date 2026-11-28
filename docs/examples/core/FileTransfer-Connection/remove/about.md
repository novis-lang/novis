Deletes one file on the server. To delete a folder, use `removeDirectory`.

Each kind of block deletes the file in its own way:

- SFTP sends `REMOVE`.
- FTP and FTPS send `DELE`.
- A `directory` block deletes the file in its folder.

`remove` throws an `IOError` when the file does not exist, when the path is a folder, or when the
server does not allow the deletion. It also throws an `IOError` when the server does not answer. In
each case, nothing is deleted.

The path is checked before anything is sent to the server. A path that starts with `/`, has a `..`
part, or has a CR or LF character throws a `RuntimeError`. An empty path also throws a
`RuntimeError`, because a file path must name a file inside the folder of the block.

A `directory` block needs the `fs.write` capability for its folder. Without it, `remove` throws a
`RuntimeError`.
