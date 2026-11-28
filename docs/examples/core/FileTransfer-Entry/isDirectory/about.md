Checks whether an entry that `list`, `walk` or `metadata` gave is a folder.

`$entry->isDirectory()` returns `true` for a folder. It returns `false` for a file and for a
symbolic link, even when the link points to a folder. A symbolic link is a name that points to
another file or folder. `walk` lists what is in every folder. It gives a link as one entry, and it
does not list what is in the link's target.

A folder has no size, so `size()` returns `null` for it. Check `isDirectory()` to skip folders
when you download files, or to collect the folders that exist on the server.

**The examples below** print the path of each folder, and print the size of each file in a folder
and the word "folder" for each folder in it. The last one checks that the folders for an upload exist.
