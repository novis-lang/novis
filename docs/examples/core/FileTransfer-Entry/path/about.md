Returns the path of a file or folder on the server. The path starts at the `root` of the block.

`list`, `walk` and `metadata` give one `Core\FileTransfer\Entry` for each file, folder or symbolic
link (a name that points to another file or folder). `$entry->path()` is the whole path below the
`root`, even when `walk` starts in a sub-folder. A walk in `reports` gives the path
`reports/2026-01.csv` for that file. The parts are separated by `/` on every system.

The server sends the names in the path, so the path is a `tainted` string. Tainted means that the
value comes from outside your program and must be checked before some uses. You can print it. A program
that passes it to `Core\IO::write` as a local path does not compile. Check it first with `Core\IO::within`,
which checks that a path stays inside a folder you name. A program that passes it to a method of
the connection, such as `remove`, does not compile either. Check the path yourself, then pass it through
`Core\Taint::assertTrusted`.

`relativePath()` gives the path below the folder that `list` or `walk` started in. `name()` gives
the last part of the path.
