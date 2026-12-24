Lists the names of the files and folders in a zip archive, in the order the archive stores them.

`entries` checks the whole list of files first. If one name in it is unsafe, `entries` throws a
`ParseError` and returns no names. These are unsafe:

- an absolute path or a drive, such as `/etc/passwd` or `C:a.txt`
- a `..` folder, a `.` folder or two slashes in a row, such as `a//b.txt`
- more than 64 folders, or a control character
- the same name twice
- a symbolic link (a file that points to another file)
- two files that use the same stored content

Bytes that are not a zip archive throw a `ParseError` too.

Each name is a `tainted string`. It came from outside the program, so check it before you use it.

The archive can be `bytes`, an open file, an uploaded file or the request body. An uploaded file or a
request body is read into memory as a whole.

**Good to know:** `entries` does not unpack any file.

**The examples below** list an archive file, catch an unsafe archive, and check an upload.
