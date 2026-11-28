Sets the modified time of a file on the server. An upload gives a file the current time. Use
`setModifiedAt` to give it the time of the original file instead.

SFTP sends `SETSTAT`, which sets the access time to the same time. SFTP can set a time from 1970 to
2106, in whole seconds. FTP and FTPS send `MFMT`, also in whole seconds. Not every FTP server has
this command. When it is missing, `setModifiedAt` throws an `IOError` that names `MFMT`.

A `directory` block sets the time of a file only. A time the system cannot store on a file, such as
one before the year 1601 on Windows, throws an `IOError`.

`setModifiedAt` throws an `IOError` when the file does not exist, or when the server does not allow
the change. A path that starts with `/`, or has a `..` part, a CR or an LF, throws a
`RuntimeError`. Then nothing is sent.

`metadata($path)->modifiedAt()` returns the modified time of a file.
