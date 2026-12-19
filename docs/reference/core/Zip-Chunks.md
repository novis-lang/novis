---
summary: one file of a zip archive in chunks of at most 64 KiB, which `Core\Zip::stream` returns. You read the chunks with a `foreach` loop
keywords: zip, unzip, stream a file from a zip archive, large file in a zip, decompress in chunks, read zip with low memory, foreach, chunks
---

`Core\Zip\Chunks` is the content of one file in a zip archive, in parts. `Core\Zip::stream` returns
it. The class has no methods. You read it with a `foreach` loop.

Each step of the loop decompresses one chunk. A chunk is a `bytes` value of at most 64 KiB. The value
is tainted. This means it comes from outside your program, and some methods do not accept it until your
program checks it. The whole file is never in memory at once.

You can also pass the chunks to a method that takes chunks, such as `Core\IO::writeStream`,
`Core\Storage::put` or `Core\Hash::of`.

You can read the chunks only once. After the last chunk, a second loop gives no items. Call
`Core\Zip::stream` again to read the file again.

The loop throws a `ParseError` when the file is larger than a limit of `stream`, or when its checksum
is wrong. Your loop has then received every earlier chunk. Use `Core\Zip::extract` for a file that must
be complete before you use it.

```nvs
<?nvs
// This creates a zip archive with one file of 150000 bytes.
string $path = Core\Path::join(Core\IO::createTemporaryDirectory(), 'archive.zip');
Core\Zip\Writer $writer = Core\Zip::createForFile($path);
$writer->add('letters.txt', Core\Bytes::repeat('a' as bytes, 150000));
$writer->finish();

Core\Zip\Chunks $chunks = Core\Zip::stream(Core\IO::readBytes($path), 'letters.txt');
foreach ($chunks as tainted bytes $chunk) {
    echo Core\Bytes::length($chunk), "\n";
}

// The chunks can be read only once, so this loop gives no items.
uint $again = 0;
foreach ($chunks as tainted bytes $chunk) {
    $again = $again + 1;
}
echo 'second loop: ', $again, "\n";
```
```output
65536
65536
18928
second loop: 0
```
