Checks whether an entry that `Core\IO::walk` found is a symbolic link or a junction.

A symbolic link is a name that points to another file or folder. A junction is a Windows link to a
folder. `$entry->isLink()` returns `true` for a link. Then `isFile()` and `isDirectory()` both
return `false`, even when the link points to a folder. For a regular file or a folder, `isLink()`
returns `false`.

`walk` never follows a link. The link itself is in the result, but the files behind it are not.
This means a link cannot make a walk leave the start folder, or go around in a circle. `path()` is
the path of the link itself. Pass it to a method such as `Core\IO::readText` to read the file the
link points to.

**The examples below** check the entries of an ordinary tree, walk a tree that has a link to a
folder, and sort each entry into a file, a folder or a link.
