Lists the files and folders in one folder of a server. The list does not include `.`, `..` or a name
that contains `/`.

You use the result in a `foreach` loop. Each item is a `Core\FileTransfer\Entry`. It has the name,
the size, the modified time, the permissions and whether the item is a file or a folder.

The folder is relative to the `root` of the `[file_transfer.<name>]` block in `nvs.toml`. An empty
string is the `root` itself. A path that starts with `/` throws a `RuntimeError`, and nothing is
sent to the server. So does a path with an empty part, a `..` part, or a NUL, CR or LF character.

The items come in the order the server sends them. A value the server does not send is `null`. If an
FTP or FTPS server does not support the `MLSD` command, `list` reads its plain text list.

An FTPS server must end the list with the TLS message `close_notify`. Without it, `list` throws an
`IOError`.

**Good to know:** the server sends the names, so each one is `tainted` (data from outside your
program). Check it before use.
