Adds one file to a zip archive that your program is writing.

The content can be `bytes`, an open `Core\IO\File`, or a file uploaded with the request.
It can also be the request body, or a loop over `bytes` values, such as a generator. `add` reads the
content in parts and writes each part right after it reads it. So a file can be larger than the
memory limit of the request. A name such as `images/logo.png` puts the file in the folder `images`.

The name is checked before anything is written. A name that is empty, starts with `/`, contains `..`
or repeats an earlier name throws a `RuntimeError`. You can still add other files.

**Good to know:** the last argument sets the compression level of one file. Use `0` for a file that
is already compressed, such as a JPEG. A generator that gives more than 4 GB throws a `RuntimeError`.
Pass a file larger than 4 GB as an open `Core\IO\File`. `add` must know the size of such a
file before it starts to write it.

**The examples below** add `bytes`, then an open file, then a generator that gives the content line by line.
