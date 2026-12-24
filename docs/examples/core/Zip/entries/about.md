Lists the names of the files and folders in a zip archive, in the order the archive stores them.

The whole archive is checked first. One unsafe name throws a `ParseError`. An absolute path, such as
`/etc/passwd`, a name with a drive, such as `C:a.txt`, and a path with a `..` folder are unsafe. A
symbolic link, a repeated name and a name
inside more than 64 folders are unsafe. Names such as `a//b.txt` and `./a.txt` are unsafe. So is a name
with a control character. Two files that use the same bytes of the archive are unsafe, because a zip
bomb can be made this way. Bytes that are not a zip archive throw a `ParseError` too.

Each name is a `tainted string`. This means it came from outside the program, so check it before you
use it.

The archive can be `bytes`, an open file, an uploaded file or the request body. An open file is read
in small pieces. An uploaded file or a request body is read into memory as a whole.

**Good to know:** `entries` reads only the list of files, which is at the end of the archive. The time
depends on the number of files, not their size.

To write an archive, use `Core\Zip::createForFile`.

**The examples below** list an archive file, catch an unsafe archive, and check an upload.
