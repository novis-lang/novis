Returns the path of a file or folder on the server. The path starts at the `root` of the block.

`list`, `walk` and `metadata` give one `Core\FileTransfer\Entry` for each file, folder or symbolic
link. A symbolic link is a name that points to another file or folder.
`$entry->path()` is the whole path below the `root` of the block. It does not change when `walk`
starts in a sub-folder. A walk in `reports` gives the path `reports/2026-01.csv` for that file.
The parts of the path are separated by `/` on every system.

The server sends the names that make up the path, so the path is a `tainted` string. Tainted means
that the value comes from outside your program and must be checked before some uses. You can print
it. A program that passes it to `Core\IO::write` as a local file path does not compile. Check it
with `Core\IO::within` first. That method checks that the path stays inside a folder you name. A
program that passes it to a method of the connection, such as `remove`, does not compile either.
Check the path yourself, and then pass it through `Core\Taint::assertTrusted`.

Use `relativePath()` for the path below the folder that `list` or `walk` started in. Use `name()`
for the last part of the path.

**The examples below** print the path of every file, compare the path with the relative path in a
sub-folder, and print the paths of files that are too large.
