Sets the modified time of a file on the server. An upload gives a file the current time. Use
`setModifiedAt` to give it the time of the original file instead.

Over SFTP, `setModifiedAt` also sets the access time of the file to the same time. SFTP can set a
time from 1970 to 2106, in whole seconds. A time before 1970 or after 2106 throws an `IOError`. FTP
and FTPS send the `MFMT` command, also in whole seconds. Not every FTP server has this command. When
it is missing, `setModifiedAt` throws an `IOError` that names `MFMT`.

A `directory` block changes the time of a file. For a folder, it throws an `IOError`. Each system
can store only some times on a file. On Windows, the earliest time is in the year 1601. A time that
the system cannot store throws an `IOError`.

`setModifiedAt` throws an `IOError` when the file does not exist, or when the server does not allow
the change. The path throws a `RuntimeError` when it starts with `/`, or has an empty part or a `..`
part. A part is the text between two `/`. A NUL, CR or LF character in the path also throws a
`RuntimeError`. In these cases, nothing is sent to the server.

`metadata($path)->modifiedAt()` returns the modified time of a file.
