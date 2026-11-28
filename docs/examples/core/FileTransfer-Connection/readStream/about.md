Reads a file from a server in chunks of at most 64 KiB, so a large file never has to fit in memory.

You use the result in a `foreach` loop, or pass it to a method that takes chunks, such as
`Core\Csv::rows`. Each chunk is `tainted bytes` (data from outside your program), because the server
sent it. The second argument is the first byte to read. With it, you can continue a download that
stopped, after the bytes you already have. When the offset is the size of the file, the loop gets
no chunks and no error. So you can use the saved size as the offset, even when the earlier download
was complete.

On SFTP, the offset is part of each read request. On FTP and FTPS, the download starts with the
`REST` command (an FTP command that sets the first byte to send). A `directory` block (a folder on
disk that replaces the server) reads the file from the offset.

**Good to know:** on FTP and FTPS, another call on the same connection during the loop ends the
download. The next chunk then throws an `IOError`. On SFTP, the download continues.
