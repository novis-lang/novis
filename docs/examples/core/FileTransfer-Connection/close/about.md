Closes the connection now. You do not need to call `close`: the connection is closed when the
request or the script ends. Call it when the program still has a lot of work to do after its last
transfer.

After `close`, every method of the connection throws a `LogicError`. Closing a connection twice is
not an error. To use the block again, call `Core\FileTransfer::open` once more. It returns a new
connection.

For an SFTP, FTPS or FTP block, the network connection to the server stays open after `close`.
The next `Core\FileTransfer::open` of the same block can use it again, without a new sign-in. This
is not done when a download or an upload on the connection has not finished. Then `close` ends the
network connection too. With `pool = false` in the block, `close` always ends it.

A `directory` block has no network connection. For it, `close` only makes the connection unusable.
