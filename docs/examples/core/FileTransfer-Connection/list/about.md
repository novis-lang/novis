Lists the files and folders in one folder of a server, without `.` and `..`.

You use the result in a `foreach` loop. Each item is a `Core\FileTransfer\Entry` with its name, its
size, its modified time and whether it is a file or a folder. The folder is relative to the block's
`root`, and an empty string is the `root` itself.

A path throws a `RuntimeError` when it starts with `/` or has a NUL, CR or LF character. A part of
the path between two `/` that is empty or `..` also throws. Then nothing is sent.

The items come in the order the server sends them. Sort the names when the order matters. On SFTP
the size, the time and the permissions come with the list. An FTP or FTPS server sends them when it
supports the `MLSD` command. Otherwise `list` reads the plain text list that the server sends. A value the
server does not send is `null`.

**Good to know:** the names come from the server, so each one is a `tainted string`. A tainted value
came from outside the program, and must be checked before some uses.
