Writes every file of a zip archive into a folder and returns the number of files it wrote. Missing
folders are created. On a server, a program may write only in folders from
`Core\IO::createTemporaryDirectory`. Other folders need the `fs.read` and `fs.write` capabilities.

Every name is checked first. One unsafe name, such as `../config.ini`, throws a `ParseError`, and no
file is written. A name that already exists throws an `IOError`.

Each file is written in blocks of 64 KiB, so it may be larger than the memory limit. Each file
has a temporary name in the same folder until it is complete and its checksum is correct.

A zip bomb is a small archive that decompresses to gigabytes. `$maxBytes` limits the
total size of all files, 1 GiB by default. `$maxRatio` is the most bytes each file may
have for each compressed byte, 1000 by default. A file over a limit throws a `ParseError`. The files
already written stay on disk. You can make both limits smaller, but not larger than the server's
settings.

To write an archive from files, use `Core\Zip::createForFile`.

**The examples below** unpack an archive file, show the limit for the whole archive, and install
themes that users upload.
