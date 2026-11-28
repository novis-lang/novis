Adds bytes to the end of a file on the server. If the file does not exist, `append` creates it.
It returns the number of bytes it wrote.

`append` takes the same content as `write`: a `bytes` value, an open `Core\IO\File`, an uploaded
file, the request body, or a list of `bytes` values.

You can use `append` to continue an upload that stopped before its end.
`metadata($path)->size()` returns the number of bytes the server already has. Then `append` sends
only the bytes after that position.

SFTP writes each part at the current end of the file. FTP and FTPS send the `APPE` command.

The folder of the file must exist. Otherwise `append` throws an `IOError`, and it creates nothing.
It also throws an `IOError` when the server does not allow the write. A path that starts with `/`,
or has a `..` part, a CR or an LF, throws a `RuntimeError`. Then nothing is sent.
