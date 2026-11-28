Deletes one empty folder on the server. To delete a file, use `remove`.

The folder must be empty. No call deletes a folder and everything in it, so one wrong path cannot
delete a whole tree of files. To delete a full folder, use `walk` to find everything in it. Delete
each file with `remove`, then each folder, the deepest first.

SFTP sends `RMDIR`, and FTP and FTPS send `RMD`.

`removeDirectory` throws an `IOError` when the folder is not empty or does not exist, or when the
server does not allow the deletion. In each case, nothing is deleted.

A path that starts with `/`, or has a `..` part, a CR or an LF, throws a `RuntimeError`. An empty
path names the folder of the block itself, and it also throws a `RuntimeError`. So the folder of the
block is never deleted.
