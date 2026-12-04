- **Two `lsp-start` runs in a row do not start from the same state, so compare rests within one
  process.** In `cold-memory-returns`'s eleventh retry, a run with `MIMALLOC_PURGE_DELAY=0`
  rested near 470 MB, and the default run after it near 310 MB. The second run read the first
  one's store, settled its index in 1.2 s instead of 7.9 s, and had a live heap 8 MB lower, so
  the levels said nothing about the purge setting. Read a setting's effect from each run's
  trend, or clear the store between runs. See `tools/nv/cmd/lsp-start.ts`.
