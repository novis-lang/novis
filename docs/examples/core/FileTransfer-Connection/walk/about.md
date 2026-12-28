Gives every file and folder below one folder of a server, one at a time, in a `foreach` loop.

Each item is a `Core\FileTransfer\Entry`. A folder comes first, then everything in it, and the items
of one folder come in name order. `relativePath()` gives the path below the folder you started at.
An empty string starts at the block's `root`. Each step of the loop reads at most one folder, so a
large tree is not read into memory at once.

`walk` works the same way over SFTP, FTPS, FTP and a `directory` block (a folder on disk that
replaces the server). A link is given as one item. The walk does not list what is in the link's target.
It does not give `.`, `..` or a name that contains `/`.

**Good to know:** a folder more than 64 levels below the start folder throws an `IOError`. A folder that is deleted
while the loop runs also throws an `IOError`, when the loop reaches it. An FTPS server must end the
list of each folder with the TLS message `close_notify`. Without it, the walk throws an `IOError`.
