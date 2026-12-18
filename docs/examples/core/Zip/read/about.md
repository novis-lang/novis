Reads one file out of a zip archive and returns its content as bytes, already decompressed.

You name the file exactly as `Core\Zip::entries` lists it. A name that is not in the archive throws
a `ParseError`. The whole archive is checked first, so an archive with one unsafe name throws even
when the file you name is safe.

The archive can be `bytes`, an open file, an uploaded `Core\Request\Part` or a
`Core\Request\BodyStream`. `read` reads the table of contents and then only the file you name. An
uploaded archive is kept in memory while it is read.

A small file in an archive can decompress to gigabytes. This is called a zip bomb. So `read` has
two limits. The first is the most bytes of output, 64 MiB by default. The second is the most bytes
of output for each compressed byte, 1000 by default. A file over either limit throws a
`ParseError`. You can make both limits smaller, but not larger than the server's settings.

`read` has the whole file in memory. For a large file, use `Core\Zip::stream`, which returns it in
chunks, or `Core\Zip::extract`, which writes it to a folder.

The content is `tainted bytes`. Tainted means that the value came from outside the program, so you
check it before you use it. The person who made the archive chose these bytes.

**The examples below** read two files from an archive file, show both limits, and import the text
files of an upload.
