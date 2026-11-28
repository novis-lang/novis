Checks whether an entry that `list`, `walk` or `metadata` gave is a file.

`$entry->isFile()` returns `true` for a file. It returns `false` for a folder and for a symbolic link,
even when the link points to a file. A symbolic link is a name that points to another file or folder.
Use `isDirectory()` to check for a folder, and `isLink()` to check for a link.

Only a file has a size, so check `isFile()` before you add up sizes or download a file. For a
folder, `size()` returns `null`.

**The examples below** check each entry in a folder, count the files and the folders, and add up
the sizes of the files in a folder.
