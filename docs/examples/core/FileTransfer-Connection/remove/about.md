Deletes one file on the server. To delete a folder, use `removeDirectory`.

The way the file is deleted depends on the kind of block:

- An SFTP block sends the `REMOVE` command to the server.
- An FTP or FTPS block sends the `DELE` command to the server.
- A `directory` block deletes the file in its folder on disk.

`remove` throws an `IOError` when the file does not exist, when the path is a folder, or when the
server does not allow the deletion. It also throws an `IOError` when the server does not answer. In
each case, nothing is deleted.

The path is checked before anything is sent to the server. The path throws a `RuntimeError` when it
starts with `/`, or has an empty part or a `..` part. A part is the text between two `/`. A NUL, CR
or LF character in the path also throws a `RuntimeError`. An empty path throws a `RuntimeError` too,
because the path must name a file inside the folder of the block.

A `directory` block needs the `fs.write` capability for its folder. Without it, `remove` throws a
`RuntimeError`.
