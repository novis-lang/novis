Adds bytes to the end of a file on the server. If the file does not exist, `append` creates it.
It returns the number of bytes it wrote.

`append` takes the same content as `write`: a `bytes` value, an open `Core\IO\File`, an uploaded
file, the request body, or an array of `bytes` values.

You can use `append` to continue an upload that stopped before its end.
`metadata($path)->size()` returns the size of the file on the server. Then `append` sends only the
bytes after that position.

On FTP and FTPS, `append` sends the `APPE` command, so the server must support it.

The folder of the file must exist. Otherwise `append` throws an `IOError`, and it creates nothing.
It also throws an `IOError` when the server does not allow the write.

A part of a path is the text between two `/`. A path throws a `RuntimeError` when it starts with
`/`, has an empty part or a `..` part, or has a NUL, CR or LF character. Then nothing is sent.
