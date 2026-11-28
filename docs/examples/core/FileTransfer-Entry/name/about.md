Returns the name of a file or folder on the server, without the folders above it.

The name is the last part of `path()`. For `reports/2026-01.csv`, the name is `2026-01.csv`. For a
folder, it is the folder's own name, such as `reports`. The name never contains a `/`.

The server sends the names, so the name is a `tainted` string. Tainted means that the value comes
from outside your program. You can print it, compare it and check its extension. A method that uses
it as a file path on your own computer, such as `Core\IO::write`, does not accept it. A page does
not accept it as HTML either. Escape it with `Core\Html::escape` first.

Use the name to check a file's extension, or to find a file with a known name. Use `path()` for
the folder the file is in.

**The examples below** print the names in one folder, compare each name with its path, and find
the reports of one year by their names.
