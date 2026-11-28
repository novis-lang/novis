Reads a file from a server in chunks of at most 64 KiB, so a large file never has to fit in memory.

You use the result in a `foreach` loop, or pass it to a method that takes chunks, such as
`Core\Csv::rows`. Each chunk is `tainted bytes` (data from outside your program), because the server
sent it. The second argument is the first byte to read. With it, a download that stopped can go on
from the bytes you already have. An offset at the end of the file gives no chunks.

On SFTP, the offset is part of each read request. On FTP and FTPS, the download starts with the
`REST` command. A `directory` block (a folder on disk that replaces
the server) reads the file from the offset.

**Good to know:** on FTP and FTPS, a call on the same connection during the loop ends the download.
The next chunk then throws an `IOError`. On SFTP the download goes on.
