Checks whether an entry that `Core\IO::walk` found is a symbolic link, or a junction on Windows.

A symbolic link is a name that points to another file or folder. `$entry->isLink()` returns `true`
for a link. Then `isFile()` and `isDirectory()` both return `false`, even when the link points to a
folder. A regular file and a folder return `false`.

`walk` never follows a link. The link itself is in the result, but the files behind it are not.
This means a link cannot make a walk leave the start folder, or go around in a circle. Use
`path()` with the other `Core\IO` methods if you want to read what the link points to.

**The examples below** check the entries of an ordinary tree, walk a tree that has a link to a
folder, and sort each entry into a file, a folder or a link.
