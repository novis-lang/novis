Returns the names of the files and folders inside a folder.

`Core\IO::list` reads one folder and returns an array with one string for each file and folder
directly inside it. Each string is only the name, such as `report.pdf`, without the folder path. Use
`Core\Path::join` to build the full path again. `.` and `..` are never in the result, and `list`
does not look inside the folders it finds.

The names are sorted by their bytes, and the order is the same on every system. So `B.txt` comes
before `a.txt`.

`list` throws an `IOError` when the path does not exist or is a file.

The result never contains a name the program may not read. A program you start from the command
line lists every name. On a server, a program may read only its application folder, except
`nvs.toml` and names that start with `.`, such as `.env` and `.git`. `list` leaves these names
out. `read = ["."]` under `[capabilities.fs]` in `nvs.toml` lets the program read the whole
application folder, with the names that start with `.`. Then `list` returns them too. Any other
folder needs the `fs.read` capability. Without it, `list` throws a `RuntimeError`.
