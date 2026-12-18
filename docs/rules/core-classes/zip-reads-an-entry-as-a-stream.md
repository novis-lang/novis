`Core\Zip::stream` gives one entry as chunks, and `Core\Zip::extract` writes each entry to disk a
block at a time. Neither holds an entry's output, so neither is bounded by what a request may hold:
both run under the streamed ceiling and the ratio of `rule:core-classes/decompression-bound`. `read`
holds its entry and stays for the small one, such as a `config.json`. Two members for two sizes are
simpler than one member every small read has to join.

**`stream`'s shape.** `Core\Zip::stream(Core\Bytes::Source $archive, string $name, uint $maxBytes,
uint $maxRatio): Core\Zip\Chunks` gives the entry as chunks of at most 64 KiB. `Core\Zip\Chunks` is
an `Iterable<tainted bytes>`, so it is a `Core\Bytes::Chunks` and every member that reads chunks
takes it. It is a named class because an `Iterable<T>` return is one, as `Core\Csv\Rows` is, and it
is its own iterator: each `advance()` decodes one chunk. `extract` runs the same decoder in a loop,
so the two members share one decode. `$maxBytes` defaults to the streamed ceiling and `$maxRatio` to the ratio, and
each lowers its half and never raises it. The bound is the one entry's. The whole archive is judged
by the directory reader before the first chunk, as for every member, so a hostile entry anywhere in
the archive stops the call before any octet is given. The CRC-32 is checked when the decoder reaches
the entry's end, before the last chunk is given, and a mismatch throws `ParseError` from that read. A
consumer has seen every earlier chunk by then, so a program that needs a file known to be whole calls
`extract`.

**`extract` never leaves a cut-off file under an entry's name.** A truncated file that looks complete
is the failure the decompression bound exists to prevent. So each entry is written to
`<name>.<16 hex>.part` beside its target, created exclusively beneath the folder's handle
(`rule:security/writes-open-beneath-a-handle`). Once its CRC-32 matches, the part file is renamed to
the entry's name without replacing anything there: an existing name throws `IOError`, as the
exclusive create does. On any failure the call removes its own part file. That is not an unwind:
the name is one this call created exclusively a moment before, never one the archive wrote. Files of
entries already finished stay, and a caller who wants all or nothing extracts into an empty folder of
its own. The bound is charged across the archive: the call's total output is under the streamed
ceiling, and each entry keeps the ratio.

**A rename without replacement is one rule on every platform**, in
`crates/nvs-runtime/src/beneath.rs`. Linux uses `renameat2` with `RENAME_NOREPLACE`, and where the
filesystem returns `EINVAL`, `linkat` and then `unlinkat`, which also fails on an existing name.
macOS uses `renameatx_np` with `RENAME_EXCL`. Windows uses `NtSetInformationFile` with
`FileRenameInformationEx` and without `FILE_RENAME_REPLACE_IF_EXISTS`.

**Reading stays random access through the central directory.** A local header can disagree with the
directory, and the directory is what every member judged, so `stream` seeks to the entry the
directory names.

- **Memory:** per streamed call, one input window of 64 KiB, one output block of 64 KiB and the
  inflater's state, whatever the entry's size. `Core\Zip\Chunks`' doc comment in `zip.rs` carries
  the measured size of a live walk, about 175 KiB with the chunk it gives.

**Declined:**
- **Forward-only reading through the local headers.** A local header can name a different entry,
  size or method than the directory that was judged, so a forward reader would decode an entry no
  check saw.
- **Removing the files of entries already finished when a later entry fails.** The destination is
  the program's, an unwind is a second walk over paths that may have changed again, and an empty
  folder of the caller's own already gives all or nothing.
- **A streaming `read`.** `read` returns `bytes`, which is held, so its bound is the held ceiling. A
  `read` with a streaming mode would be one member with two return shapes.
