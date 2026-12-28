Reads a file from a server in chunks of at most 64 KiB, so a large file never has to fit in memory.

You use the result in a `foreach` loop, or pass it to a method that takes chunks, such as
`Core\Csv::rows`. Each chunk is `tainted bytes` (data from outside your program), because the server
sent it.

The second argument, `$offset`, is the position of the first byte to read. The default is `0`, the
start of the file. To continue a download that stopped, pass the number of bytes you already have. If
you already have the whole file, the loop gets no chunks and no error.

An FTP or FTPS server must support the `REST` command (start at a position) for an offset above `0`.
If it does not, the call throws an `IOError`.

An FTPS server must end the download with the TLS message `close_notify`. Without it, the loop
throws an `IOError`.

**Good to know:** on FTP and FTPS, another call on the same connection during the loop ends the
download. The next chunk then throws an `IOError`. On SFTP, the download continues.
