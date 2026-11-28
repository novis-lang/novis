Returns the path of a file or folder below the folder that `list` or `walk` started in.

A walk in `reports` gives the relative path `2026-01.csv` for the file `reports/2026-01.csv`. A file
two levels down has the relative path `archive/2025-12.csv`. For `list`, the relative path is the
same as `name()`, because `list` reads only one folder. For `metadata`, it is the same as `path()`.
The parts of the path are separated by `/` on every system.

The server sends the names, so the relative path is a `tainted` string. Tainted means that the value
comes from outside your program and must be checked before some uses. You can print it. To use it
as a file path on your own computer, check it with `Core\IO::within` first. That method checks that
the path stays inside a folder you name.

Use `path()` for the whole path below the `root` of the block.

**The examples below** walk a sub-folder, compare `list`, `walk` and `metadata`, and print a folder
tree.
