Checks whether an entry that `Core\IO::walk` found is a folder.

`$entry->isDirectory()` returns `true` for a folder. It returns `false` for a file. It also returns
`false` for a symbolic link to a folder. It also returns `false` for a junction, which is a Windows
link to a folder. `walk` does not go into a link.

`walk` gets the kind of each entry when it reads the folder, so `isDirectory` does not read the disk
again. `walk` gives each folder before the entries inside it. An empty folder is in the result too.

**The examples below** list the folders of a tree, print a tree with a `/` after each folder name,
and count the photos in each folder.
