- **A memory figure is read with the server at rest, and from a start you name.** A sample taken
  right after a notification races the server's work on it: `lsp-start --walk` sampled after
  `didClose` and caught one edit's 175 MB analysis in flight, which three sessions chased as a
  "transient". Sample at every step (`--every 1`) before believing a pattern seen every tenth.
  The start matters too: right after a `relink` the first run reindexes cold, and the heap then
  already holds the fill a warm start shows as a rise of several hundred MB. Warm the index with
  one plain run first. See `tools/nv/cmd/lsp-start.ts` `handled`.
