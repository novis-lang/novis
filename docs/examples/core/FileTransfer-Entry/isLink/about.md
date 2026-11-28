Checks whether an entry that `list`, `walk` or `metadata` gave is a symbolic link.

A symbolic link is a name that points to another file or folder. `$entry->isLink()` returns `true`
for a link. Then `isFile()` and `isDirectory()` both return `false`, even when the link points to a
folder. For a regular file or a folder, `isLink()` returns `false`.

`walk` never follows a link. The link itself is in the result, but the files behind it are not. So
a link on the server cannot make a walk go around in a circle. `path()` is the path of the link
itself.

A link can point to a file outside the folder you work with. A program that copies files usually
skips links, or checks them by hand.

**The examples below** check the entries of a folder without links, sort each entry into a file, a
folder or a link, and count the links a backup skips.
