Writes every file of a zip archive into a folder and returns the number of files it wrote. Missing
folders are created.

A program can write in a folder from `Core\IO::createTemporaryDirectory`. Any other folder needs the
`fs.read` and `fs.write` permissions in the server's settings.

Every name is checked first. One unsafe name, such as `../config.ini`, throws a `ParseError`, and no
file is written. A file that already exists throws an `IOError`.

Each file is written in small parts, so it can be larger than the memory limit. The file has a
temporary name until it is complete.

A zip bomb is a small archive that decompresses to gigabytes. Two limits protect against it:

- `$maxBytes` is the largest total size of all files, 1 GiB by default.
- `$maxRatio` is the most bytes a file may have for each compressed byte, 1000 by default.

You can pass lower limits, but not higher ones than the server allows. A file over a limit throws
a `ParseError`. The files that are already complete stay on disk.

To write an archive, use `Core\Zip::createForFile`.

**The examples below** unpack an archive file, show the limit for the whole archive, and install
themes that users upload.
