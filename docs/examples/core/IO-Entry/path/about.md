Returns the full path of a file or folder that `Core\IO::walk` found.

`$entry->path()` is the folder you gave to `walk`, joined to `relativePath()`. You can pass it to
`Core\IO::readText`, `Core\IO::open`, `Core\IO::copy` or `Core\IO::metadata`. The start folder is
kept exactly as you wrote it. For example, a start folder `photos/2024/..` gives paths that start
with `photos/2024/..`.

The parts are joined the way `Core\Path::join` joins them. On Windows, the separator is `\`, and on
other systems it is `/`. The constant `Core\Path::SEPARATOR` is the separator of the system the
program runs on.

**The examples below** read a file with `path()`, show that it is the start folder joined to
`relativePath()`, and copy every photo of one year into an archive folder.
