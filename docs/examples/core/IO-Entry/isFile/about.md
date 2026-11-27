Checks whether an entry that `Core\IO::walk` found is a regular file.

`$entry->isFile()` returns `true` for a regular file. It returns `false` for a folder and for a
symbolic link. It also returns `false` for rare kinds of entry, such as a device or a named pipe.

`walk` gets the kind of each entry when it reads the folder, so `isFile` does not read the disk
again. The result does not change later. If the file is replaced by a folder with the same name,
the entry still returns `true`. Call `Core\IO::isFile($entry->path())` to check the path again.

**The examples below** label each entry as a file or a folder, count the files in a tree, and write
an index of every file.
