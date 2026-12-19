A `Core\Zip\Writer` writes each entry as it reads it, and never holds an entry or the archive.
**Streaming is the only way to write a zip.** Each entry is framed with a data descriptor
(general-purpose bit 3), so the writer never seeks back, exactly as `rule:core-classes/spreadsheet-writes-as-a-stream` frames xlsx.

**The two targets**, each a `Core\Zip` static method:

| Method | Where the bytes go |
|---|---|
| `createForFile(#[Core\Path] string $path, uint $level = 6)` | `<path>.<16 hex>.part`, renamed to `$path` by `finish()`. A failed write or a failed `finish()` deletes the part file |
| `createForDownload(string $name, uint $level = 6)` | The response. It sets `Content-Disposition` with `$name` and opens `Core\Response::startStream('application/zip', null, null, $name)` at once, so the headers leave before the first entry and each entry leaves as it is compressed |

`createForFile` needs `fs.write` for the path's folder, as `Core\IO::open` in `Write` mode does.
`createForDownload` needs nothing beyond a request. A download the program never finishes is cut off
and logged through `startStream`'s `$mustEnd`, exactly as a workbook's is. A reader of the path sees
the old file or the whole new one, never half of one. A program that needs the archive's bytes, for a
mail attachment or `Core\Storage::put`, writes it to a file under
`Core\IO::createTemporaryDirectory()` and passes the file.

**The writer has three members.**

- `add(string $name, Core\Bytes::Source|Core\Bytes::Chunks $content, ?uint $level = null): void`
  writes one entry from any source `rule:core-api/a-member-takes-the-source-the-program-holds` names.
  A `Core\Bytes::Chunks` is read once, forward, as `Core\IO::writeStream` reads it. `$level`
  replaces the writer's level for this entry, such as `0` for a JPEG that does not compress.
- `finish(): uint` writes the central directory and the end record, ends the target, and returns
  the archive's size in bytes. A second `finish()`, or an `add` after it, throws `LogicError`.
- There is no folder entry. A folder exists in the archive because a file's name contains it.

**The level is deflate's own number**, `0` to `9`
(`rule:core-classes/a-compression-level-is-the-codec-s-own-number`), and one outside it throws
`RuntimeError`. Levels `1` to `9` write deflate (method 8) through `miniz_oxide`'s compressor at that
level. Level `0` writes:

- **method 0 (stored), with the size and CRC-32 in the local header**, when `$content` is `bytes`.
  Both are known before the entry is written, and an EPUB's or an ODF's `mimetype` entry needs
  exactly this shape.
- **method 8 with stored deflate blocks and a data descriptor** for every other source. A stored
  entry with a data descriptor is legal, but a forward-only reader such as Java's `ZipInputStream`
  cannot find its end. Stored deflate blocks cost 5 bytes per 64 KiB, and every reader takes them.

**A name is judged by the reader's own predicate, before a byte of the entry is written.** The writer
calls the one function `Core\Zip`'s reader judges a name with: no empty name, no absolute path or
drive, no `..`, at most `MAX_FOLDERS` folders, no empty or `.` folder, and no control character.
`./a.txt` and `a//b.txt` are second names for one file, and extracting both would fail, so the reader
throws `ParseError` for the archive. The writer also refuses a name already added, a name containing
`\` (the separator is `/`) and a name ending in `/`. Each throws `RuntimeError`, the class `Core\Storage::put` throws for a bad key, with a message naming
the entry. So every archive Novis writes is one Novis reads. It also extracts, except two names that
differ only in case on a file system that ignores case. A `tainted string` name is accepted, because
it is judged. A download's name is accepted too, because `content_disposition` writes printable ASCII
for every name.

**A refused argument leaves the writer open, and a failed write stops it.** A name or a level is
judged before anything is written. A failure part way through an entry leaves a cut entry, so the
part file is deleted and every later call throws `LogicError`. A failed download is left unended, so
the request's end cuts it off: ending the stream would send a short archive as a complete one. A
writer the program drops before `finish()` deletes its part file.

**Zip64 is written only where a field does not fit.** An archive whose offsets, sizes and entry count
fit 32 and 16 bits has no zip64 record, so every old reader opens it. Past 65535 entries or a 4 GiB
offset, the zip64 end record, its locator and a central-directory zip64 extra are written. An entry
whose size is known before it is written, which is `bytes` or a file that can seek, gets a local zip64
extra and an 8-byte data descriptor when its worst deflated size could reach `0xFFFF_0000` bytes, as
APPNOTE 4.3.9.2 says. Every other source is written as an entry of unknown size, and `add` throws
`RuntimeError` when one passes `0xFFFF_0000` bytes, saying to pass a file instead. The limits are a
value, `nvs_zip_frame::Limits`, so a test in any crate passes smaller ones and never writes 4 GiB.

**Every entry has one time, the time the writer was created.** The DOS date field carries it in UTC,
and an extended-timestamp extra field (0x5455) carries the Unix time, so Info-ZIP, 7-Zip and macOS
show the right time in every zone. Every entry is recorded as made on Unix with mode `0644`.

**One crate frames a zip.** `crates/nvs-zip-frame` holds the local headers, the data descriptors, the
central directory, zip64 and the stored and deflate paths. It depends on `miniz_oxide` and `crc32fast`
alone and builds for the host and for `wasm32-wasip2`. `Core\Zip`'s writer and the spreadsheet
component both frame through it. The spreadsheet passes its fixed 1980-01-01 time and keeps zip64 off,
so its output bytes and `rule:core-classes/spreadsheet-output-is-inert` do not change.

**`Content-Disposition` is built in Rust in `response.rs`**, following RFC 6266 the way the
spreadsheet's Novis `disposition` does: an ASCII `filename` with `_` for anything else, and a
`filename*` in UTF-8. A test compares the two for the same names.

The tradeoffs. **Performance:** an entry is compressed once and written once, and a download starts
before the first entry is read. **Usability:** an export is a loop of `add` and one `finish`, from
whatever source the program holds. **Simplicity:** one way to write, three members, and the reader's
own name rules.

- **Memory** (`rule:programs/memory-priority`): per open writer, attributable to its request, one
  deflate compressor reused across entries, one output block, and per entry its name twice plus about
  60 bytes for its central directory row, until `finish()`. An empty writer is about 320 KB, almost
  all of it the compressor. Nothing grows with the archive's total size.

**Declined:**
- **An in-memory target.** It holds the whole archive, which is the memory an export must not cost.
  A temporary file gives a program the same bytes at a constant footprint.
- **`createForStream`, a writer over a file the program already opened.** The two targets cover
  every case asked for, and a third is a third set of rules for a part file and a cut-off download.
- **Methods 12 (bzip2), 14 (LZMA) and 93 (zstd).** Windows Explorer and macOS Archive Utility do not
  all open them, and `Core\Zip` itself does not read them.
- **Folder entries.** A folder exists because a name contains it, and an empty folder is not a thing
  an archive of files needs.
- **A per-entry time.** Nobody has asked for one, and it is one more parameter on every `add`.
- **A mode or an executable bit, and symlinks.** The reader refuses symlinks, so the writer writes
  none, and a mode is a promise about a filesystem the archive may never reach.
- **Encryption.** ZipCrypto is broken, and WinZip AES is a vendor extension. A program that needs a
  sealed archive encrypts the file with `Core\Crypto`.
- **A `Core\Response` member for `Content-Disposition`.** That is a change to the `Core` API this
  writer does not need.
