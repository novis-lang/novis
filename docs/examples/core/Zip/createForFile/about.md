Starts a zip archive that your program writes to a file, one file of the archive at a time.

`Core\Zip::createForFile` returns a `Core\Zip\Writer`. Call `add` once for each file, and `finish`
at the end. `add` compresses the content while it reads it, so the archive can be larger than the
memory limit.

The archive is first written to a temporary file in the same folder. `finish` renames that file to
your path and returns the size of the archive in bytes. A file already at the path is replaced. If
the program stops before `finish`, the temporary file is deleted.

The level is from `0` to `9`, the same as `gzip`. `0` stores the files without compressing them.

**Good to know:** `add` checks each name before it writes anything. A name with `..`, a `\`, a drive
or a leading `/` throws a `RuntimeError`, and so does a name already in the archive. The writer
stays open, so you can add the other files.

**The examples below** put a folder of files into an archive, store one file at level `0`, and show
a name that throws.
