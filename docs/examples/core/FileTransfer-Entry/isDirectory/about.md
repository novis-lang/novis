Checks whether an entry that `list`, `walk` or `metadata` gave is a folder.

`$entry->isDirectory()` returns `true` for a folder. It returns `false` for a file and for a
symbolic link, even when the link points to a folder. A symbolic link is a name that points to
another file or folder. `walk` goes into every folder, and never into a link.

A folder has no size, so `size()` returns `null` for it. Check `isDirectory()` to skip folders
when you download files, or to collect the folders that exist on the server.

**The examples below** print the path of each folder, print the files of a folder with their sizes,
and check that the folders for an upload exist.
