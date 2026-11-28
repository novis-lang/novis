Sets the modified time of a file on the server. An upload gives a file the current time. Use
`setModifiedAt` to give it the time of the original file instead.

Over SFTP, `setModifiedAt` also sets the access time of the file to the same time. SFTP can set a
time from 1970 to 2106, in whole seconds, and another time throws an `IOError`. FTP and FTPS send
the `MFMT` command, also in whole seconds. When the server does not have this command,
`setModifiedAt` throws an `IOError` that names `MFMT`.

A `directory` block changes the time of a file. For a folder, it throws an `IOError`. A time that
the system cannot store throws an `IOError`. On Windows, the earliest time is in the year 1601.

`setModifiedAt` throws an `IOError` when the file does not exist or the server does not allow the
change. A path throws a `RuntimeError` when it starts with `/` or has a NUL, CR or LF character. A
part of the path between two `/` that is empty or `..` also throws. Then nothing is sent.

`metadata($path)->modifiedAt()` returns the modified time of a file.
