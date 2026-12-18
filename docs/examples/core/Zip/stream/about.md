Gives one file out of a zip archive as chunks of decompressed bytes, at most 64 KiB each.

You use the result in a `foreach` loop, or pass it to a method that takes chunks, such as
`Core\IO::writeStream`. Only one chunk is in memory at a time, so the file can be larger than the
memory limit. Each chunk is `tainted bytes`, because the person who made the archive chose it.

Before `stream` returns, it checks every name in the archive, as `Core\Zip::entries` does. A name
such as `../config.php` throws a `ParseError`.

A file has two limits. The first is the most bytes of output, 1 GiB by default. The second is the
most bytes of output for each compressed byte, 1000 by default. The server settings `[limits]
max_decompressed_streamed` and `[limits] max_decompression_ratio` set their largest values. A file
over a limit throws a `ParseError` inside the loop.

The archive has a CRC-32 checksum of each file. `stream` checks it at the end of the file, before
it gives the last chunk. A wrong checksum throws a `ParseError`. Your loop has then received the
earlier chunks. Use `Core\Zip::extract` for a file that must be complete before you use it.

**The examples below** save a large file, save it on a storage disk, and check its SHA-256 checksum.
