Returns the path of a file or folder on the server. The path starts at the `root` of the block.

`list`, `walk` and `metadata` give one `Core\FileTransfer\Entry` for each file, folder or link.
`$entry->path()` is the whole path below the `root` of the block. It does not change when `walk`
starts in a sub-folder. A walk in `reports` gives the path `reports/2026-01.csv` for that file.
The parts of the path are separated by `/` on every system.

The server sends the names, so the path is a `tainted` string. Tainted means that the value comes
from outside your program. You can print it. A method that uses it as a file path on your own
computer, such as `Core\IO::write`, does not accept it. Check it with `Core\IO::within` first.

Use `relativePath()` for the path below the folder that `list` or `walk` started in. Use `name()`
for the last part of the path.

**The examples below** print the path of every file, compare the path with the relative path in a
sub-folder, and print the paths of files that are too large.
