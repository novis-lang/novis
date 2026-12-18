Starts a zip archive that your program writes to a file, one file of the archive at a time.

`Core\Zip::createForFile` returns a `Core\Zip\Writer`. Call `add` once for each file, and `finish`
at the end. `add` compresses the content while it reads it. So the archive can be larger than the
memory limit of the request.

The archive is first written to a temporary file in the same folder. `finish` renames that file to
your path and returns the size of the archive in bytes. A file already at the path is replaced. If
the program never calls `finish`, the temporary file is deleted.

The level is from `0` to `9`, as in `gzip`. The default is `6`. Level `0` adds the files without
compressing them. Level `9` gives the smallest archive.

**Good to know:** `add` checks each name before it writes anything. An unsafe name, such as
`../a.txt`, throws a `RuntimeError`. So does a name that is already in the archive. The writer stays
open, so you can add the other files.

**The examples below** put a folder of files into an archive, add one file without compression at
level `0`, and show a name that throws.
