Lists the files and folders in one folder of a server, without `.` and `..`.

You use the result in a `foreach` loop. Each item is a `Core\FileTransfer\Entry` with its name, its
size, its modified time and whether it is a file or a folder. The folder is relative to the block's
`root`, and an empty string is the `root` itself. A path with a `..` part, or one that starts with
`/`, throws a `RuntimeError` before anything is sent.

The order of the items is the order the server sends them. Sort the names when the order matters.
On SFTP the size, the time and the permissions come with the list. An FTP or FTPS server sends them
when it supports `MLSD`. Otherwise `list` reads the `ls -l` form, and a value the server does not send
is `null`. A `directory` block (a folder on disk that replaces the server) lists that folder.

**Good to know:** the names come from the server, so each one is a `tainted string`.
