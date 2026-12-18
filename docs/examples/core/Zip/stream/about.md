Gives one file out of a zip archive as chunks of decompressed bytes, at most 64 KiB each.

You use the result in a `foreach` loop, or pass it to a method such as `Core\IO::writeStream`. Only one chunk is in memory at a time, so the file can be larger than the
memory limit. Each chunk is `tainted bytes`, because the person who made the archive chose it.

`stream` checks every name in the archive before your loop starts. A name such as `../config.php`
throws a `ParseError`.

A file has two limits. The first is the most bytes of output, 1 GiB by default. The second is the
most bytes of output for each compressed byte, 1000 by default. The server settings `[limits] max_decompressed_streamed` and
`[limits] max_decompression_ratio` set their largest values. A file over a limit throws a
`ParseError` inside the loop.

`stream` checks the file's CRC-32 checksum before it gives the last chunk. Your loop has then
received every earlier chunk. A wrong checksum throws a `ParseError`. Use `Core\Zip::extract` for a file that
must be complete before you use it.

**The examples below** save a large file, save it on a storage disk, and check its SHA-256 checksum.
