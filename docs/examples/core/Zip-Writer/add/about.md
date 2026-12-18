Adds one file to a zip archive that your program is writing.

The content can be `bytes`, an open `Core\IO\File`, an uploaded file, the request body, or a loop
over `bytes` values, such as a generator. `add` reads the content once, from start to end. Each
chunk is compressed and written at once, so a file can be larger than the memory limit. A name such
as `images/logo.png` puts the file in a folder.

The name is checked before anything is written. A name that is empty, starts with `/`, contains `..`
or repeats an earlier name throws a `RuntimeError`. The writer stays open, so you can still add other
files.

**Good to know:** the last argument sets the compression level of one file. Use `0` for a file that
is already compressed, such as a JPEG. A generator that gives more than 4 GB throws a `RuntimeError`.
Pass an open file for such a large file instead.

**The examples below** add `bytes`, then an open file, then a generator that gives the chunks.
