Writes every file of a zip archive into a folder and returns the number of files it wrote. Missing
folders are created. On a server, a program may write only in folders from
`Core\IO::createTemporaryDirectory`. Other folders need the `fs.read` and `fs.write` capabilities.

Every name is checked first. One unsafe name, such as `../config.ini`, throws a `ParseError`, and no
file is written. A name that already exists throws an `IOError`.

The archive can be `bytes`, an open file or an upload. Each file is written in blocks of 64 KiB, so
it may be larger than the memory limit. `extract` writes each file under a temporary name first. It
renames the file only when the file is complete and its checksum is correct. If a file fails,
nothing stays under its name.

A small archive can decompress to gigabytes, which is called a zip bomb. So `extract` has two
limits. `$maxBytes` is the most bytes all files together may have. The server setting `[limits]
max_decompressed_streamed` sets its largest value, 1 GiB by default. `$maxRatio` is the most bytes
each file may have for each byte it takes in the archive, 1000 by default. A file over a limit
throws a `ParseError`. The files that were already written stay on disk. You can make both limits
smaller, but not larger than the server's settings.

**The examples below** unpack an archive file, show the limit for the whole archive, and install
themes that users upload.
