Closes the connection now. You do not need to call `close`: the connection is closed when the
request or the script ends. Call it when the program still has a lot of work to do after its last
transfer.

After `close`, every method of the connection throws a `LogicError`. Closing a connection twice is
not an error. To use the block again, call `Core\FileTransfer::open` once more. It returns a new
connection.

For an SFTP, FTPS or FTP block, `close` gives the connection back to the pool of the block. The
next request that opens the block can then use it without a new sign-in. A connection with a
download or an upload that has not finished is not given back. It is closed. A `directory` block
has no network connection, so `close` only ends your use of it.
