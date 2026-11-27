Checks whether an entry that `Core\IO::walk` found is a folder.

`$entry->isDirectory()` returns `true` for a folder. It returns `false` for a file. It also returns
`false` for a symbolic link to a folder, and for a junction on Windows. `walk` does not go into a
link.

The walk learns the kind when it reads the folder, so `isDirectory` does not read the disk again. A
folder comes first in the result, then everything inside it. An empty folder is in the result too.

**The examples below** list the folders of a tree, print a tree with a `/` after each folder name,
and count the photos in each folder.
