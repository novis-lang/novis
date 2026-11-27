Returns every file and folder inside a folder, including the ones in its sub-folders.

`Core\IO::walk` gives one `Core\IO\Entry` for each file and folder. `relativePath()` is the path
from the starting folder, such as `images/logo.png`, and `path()` is the full path. `isFile()`,
`isDirectory()` and `isLink()` tell you what the entry is. `walk` does not follow a symbolic link.

The order is the same on every system. A folder comes first, then everything inside it. The names
inside one folder are sorted by their bytes, so `B.txt` comes before `a.txt`. `walk` reads one
folder at a time while the loop runs. After a `break`, a second loop goes on where the first one
stopped.

The `skip` option takes patterns in the syntax of `Core\Path::matches`. An entry whose
`relativePath()` matches is left out, and `walk` does not open a matching folder.

`walk` throws an `IOError` when the path does not exist or is a file. The result never contains an
entry the program may not read. On a server, this leaves out `nvs.toml` and names that start with
`.`. A folder outside the application folder needs the `fs.read` capability. Without it, `walk`
throws a `RuntimeError`.
