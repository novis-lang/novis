Returns the name of a file or folder on the server, without the folders above it.

The name is the last part of `path()`. For `reports/2026-01.csv`, the name is `2026-01.csv`. For a
folder, it is the folder's own name, such as `reports`. The name never contains a `/`.

The server sends the names, so the name is a `tainted` string. Tainted means that the value comes
from outside your program and must be checked before some uses. You can print it, compare it and
check its extension. A program that passes it to `Core\IO::write` as a local file path does not
compile. A program that stores it in a `Core\Html\Markup` variable to use it as HTML does not
compile either. Escape it with `Core\Html::escape` first.

Use the name to check a file's extension, or to find a file with a known name. Use `path()` for
the folder the file is in.

**The examples below** print the names in one folder, compare each name with its path, and find
the reports of one year by their names.
