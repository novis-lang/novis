Uploads bytes to a file on a server and returns the number of bytes written.

The content can be a `bytes` value, an open `Core\IO\File`, an uploaded file, the request body, or
chunks such as an array of `bytes`. A file or chunks are sent piece by piece, so a large file never
has to fit in memory. A file that is there already is replaced. A folder that does not exist throws
an `IOError`.

By default the write is atomic (all or nothing). `write` first writes a file
`<name>.<16 hex digits>.part` in the same folder. When the last byte is written, that file is renamed
to the name you gave. So a partner never reads half a file. If the write fails, the `.part` file is
deleted. With `false` as the third argument, `write` writes to the file directly. Use that only for a
server that does not allow renames.

This works the same way over SFTP, FTPS, FTP and a `directory` block (a folder on disk that replaces
the server).
