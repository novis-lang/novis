# Zip fixtures

Archives a conformance case copies with `--COPY--`, for an entry too large to write as base64 in the
case.

- `two-entries-of-32-mib.zip`: `first.bin` and `second.bin`, each 32 MiB of zeros with one counter
  byte (`1 + i % 200`) every 16 KiB, deflated at level 9. They decompress at about 870:1, under the
  default ratio of 1000:1. Their SHA-256 is
  `fb1b8efdd482776485a649073eb266120fba0d6c4fe4b8e379db451a2e3ae84f`. Python's `zipfile` writes
  it, with each entry's date set to 2026-01-01 so the file is the same on every run.
