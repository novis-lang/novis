Returns every file and folder inside a folder, including the ones in its sub-folders.

`Core\IO::walk` gives one `Core\IO\Entry` for each file and folder. `relativePath()` is the path
from the starting folder, such as `images/logo.png`, and `path()` is the full path. A symbolic link
is an entry, and its `isLink()` is `true`. `walk` does not read what the link points to.

The order is the same on every system. A folder comes before everything inside it. The
names inside one folder are sorted by their bytes, so `B.txt` comes before `a.txt`. `walk` reads
one folder at a time while the loop runs. After a `break`, a second loop over the same value
continues with the next entry.

The `skip` option takes patterns in the syntax of `Core\Path::matches`. An entry whose
`relativePath()` matches is left out. `walk` does not read what is inside a matching folder.

`walk` throws an `IOError` when the path does not exist or is a file. The result never contains an
entry the program may not read. On a server, `walk` leaves out `nvs.toml` and the names that start
with `.`. A folder outside the application folder needs the `fs.read` capability, or `walk`
throws a `RuntimeError`.
