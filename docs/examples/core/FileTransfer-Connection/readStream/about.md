Reads a file from a server in chunks of at most 64 KiB, so a large file never has to fit in memory.

You use the result in a `foreach` loop, or pass it to a method that takes chunks, such as
`Core\Csv::rows`. Each chunk is `tainted bytes` (data from outside your program), because the server
sent it. The second argument is the first byte to read. With it, you can continue a download that
stopped, after the bytes you already have. When the offset is the size of the file, the loop gets
no chunks and no error. So you can use the saved size as the offset, even when the earlier download
was complete.

On FTP and FTPS, the `REST` command sends the offset to the server. A `directory` block (a folder on
disk that replaces the server) reads the file from the offset.

An FTPS server must end the download with the TLS message `close_notify`. Without it, the loop
throws an `IOError`.

**Good to know:** on FTP and FTPS, another call on the same connection during the loop ends the
download. The next chunk then throws an `IOError`. On SFTP, the download continues.
