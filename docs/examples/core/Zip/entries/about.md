Lists the names of the files and folders in a zip archive, in the order the archive stores them.

The whole archive is checked first. One unsafe name throws a `ParseError`. A name is unsafe when it
starts at the root, such as `/etc/passwd`, or goes up a folder with `..`. A symbolic link, a repeated
name and a name inside more than 64 folders are also unsafe. So is a name with an empty folder, a `.`
folder or a control character, such as `a//b.txt` or `./a.txt`. Bytes that are not a zip archive throw
a `ParseError` too.

Each name is a `tainted string`. This means it came from outside the program, so check it before you
use it.

The archive can be `bytes`, an open file, an uploaded file or the request body. An open file is read
in small pieces, and an uploaded file as a whole.

**Good to know:** `entries` reads only the list of files at the end of the archive. The time depends
on the number of files. Their size does not matter.

To write an archive, use `Core\Zip::createForFile`.

**The examples below** list an archive file, catch an unsafe archive, and check an upload.
