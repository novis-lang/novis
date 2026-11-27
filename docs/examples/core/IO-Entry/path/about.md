Returns the full path of a file or folder that `Core\IO::walk` found.

`$entry->path()` is the folder you gave to `walk`, then the path of the entry inside it. You can
pass it to `Core\IO::readText`, `Core\IO::open`, `Core\IO::copy` or `Core\IO::metadata`. The start
folder is kept as you wrote it. If you wrote a `..` in it, the `..` is also in every path.

The parts are joined the way `Core\Path::join` joins them. On Windows, the separator is `\`, and on
other systems it is `/`. `Core\Path::SEPARATOR` is the separator of the system the program runs on.

**The examples below** read a file with `path()`, show that it is the start folder joined to
`relativePath()`, and copy every photo of one year into an archive folder.
