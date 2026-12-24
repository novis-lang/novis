Lists the names of the files and folders in a zip archive, in the order the archive stores them.

`entries` checks the whole list of files first. If one file or folder in it is unsafe, `entries` throws
a `ParseError` and returns no names. These are unsafe:

- an absolute path, such as `/etc/passwd`, or a name with a drive, such as `C:a.txt`
- a path with a `..` folder or a `.` folder, such as `../a.txt` or `./a.txt`
- a path with two slashes in a row, such as `a//b.txt`
- a path with more than 64 folders
- a name with a control character, such as a line break
- two files with the same name
- a symbolic link (a file that points to another file)
- two files whose content is stored in the same place in the archive. A zip bomb (a small archive that
  unpacks to a very large size) can be made this way.

Bytes that are not a zip archive throw a `ParseError` too.

Each name is a `tainted string`. This means it came from outside the program, so check it before you
use it.

The archive can be `bytes`, an open file, an uploaded file or the request body. An open file is read
in small pieces. An uploaded file or a request body is read into memory as a whole.

**Good to know:** `entries` does not unpack any file. It uses only the list of files, which is at the
end of the archive. For `bytes` and an open file, the time depends on the number of files, not on
their size.

To write an archive, use `Core\Zip::createForFile`.

**The examples below** list an archive file, catch an unsafe archive, and check an upload.
