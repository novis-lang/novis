Gives every file and folder below one folder of a server, one at a time, in a `foreach` loop.

You pass the start folder. It is relative to the `root` of the `[file_transfer.<name>]` block in
`nvs.toml`, and an empty string is the `root` itself. Each step of the loop reads at most one folder,
so a large tree is not read into memory at once.

Each item is a `Core\FileTransfer\Entry`. Its method `relativePath()` gives the path below the start
folder. The loop gives a folder first and then everything in it. The items of one folder come in name
order. The loop does not give `.`, `..` or a name that contains `/`.

A symbolic link (a name that points to another file or folder) is one item. The loop does not read
the folder it points to.

**Good to know:** the loop throws an `IOError` when it reaches a folder that no longer exists, or one
more than 64 levels below the start folder. An FTPS server must end each list with the TLS message
`close_notify`. Without it, the loop also throws an `IOError`.
