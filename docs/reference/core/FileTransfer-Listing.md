---
summary: the files and folders in one folder on a server, which `list` returns one at a time. You read the entries with a `foreach` loop
keywords: list files on a server, sftp directory listing, ftp listing, files in a remote folder
---

`Core\FileTransfer\Listing` gives the files and folders in one folder on a server.
`Core\FileTransfer\Connection::list` returns it. You read it with a `foreach` loop. Each item is a
`Core\FileTransfer\Entry`.

The listing does not include `.` and `..`. The server chooses the order of the entries. Sort the
names yourself when the order matters.

A listing gives what is directly in the folder. It does not give what is in its sub-folders.
`walk` gives every file and folder below a folder.
