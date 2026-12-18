Writes every file of a zip archive into a folder and returns the number of files it wrote. Missing
folders are created. On a server, a program may write only in folders from
`Core\IO::createTemporaryDirectory`. Other folders need the `fs.read` and `fs.write` capabilities.

Every name is checked first. One unsafe name, such as `../config.ini`, throws a `ParseError`, and no
file is written. A name that already exists throws an `IOError`.

The archive can be `bytes`, an open file or an upload. Each file is written in blocks of 64 KiB, so
it may be larger than the memory limit. It gets its name only
when it is complete and correct. A file that fails leaves nothing under its name.

A small archive can decompress to gigabytes, which is called a zip bomb. All files together may have
at most `[limits] max_decompressed_streamed` bytes, 1 GiB by default. Each file also has the ratio
limit of `Core\Zip::read`. A file over a limit throws a `ParseError`, and the files before it stay.
The third and fourth arguments can lower both limits.

**The examples below** unpack an archive file, show the limit for the whole archive, and install
themes that users upload.
