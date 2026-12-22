- **Before you trust a green fuzz search, read the sizes of its corpus.** In `generated-programs-agree`
  stage 5, an hour of `programs` found nothing, and its largest input had 4 bytes: libFuzzer starts at 4
  and grows only after many runs, which a slow target never makes. Whole inputs found a leak in minutes.
  Give a target that draws from bytes a length in `DRAWS`, and list `/var/tmp/nvs-fuzz-corpus/<target>`.
  `until: gone tools/nv/cmd/fuzz.ts:DRAWS`
