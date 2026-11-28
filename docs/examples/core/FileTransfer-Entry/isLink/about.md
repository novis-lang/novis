Checks whether an entry is a symbolic link. You get entries from `list` and `walk`. `metadata`
gives the entry of one path.

A symbolic link is a name that points to another file or folder. `$entry->isLink()` returns `true`
for a link. Then `isFile()` and `isDirectory()` both return `false`, even when the link points to a
folder. For a regular file or a folder, `isLink()` returns `false`.

`walk` never follows a link. The result has the link, but not the files in the folder it points to.
So a link to a folder above it cannot make `walk` read the same files again and again. `path()` is
the path of the link itself.

A link can point to a file outside the folder you work with. A program that copies files usually
skips links, or checks them by hand.

**The examples below** check the entries of a folder without links, sort each entry into a file, a
folder or a link, and count the links a backup skips.
