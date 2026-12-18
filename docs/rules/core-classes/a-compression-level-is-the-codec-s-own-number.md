A compression level is the number the codec's own tools use, checked against that codec's range. A
programmer already knows these numbers from `gzip -9`, `brotli -q 11` and `zstd -1`, so a level is
that number and never a Novis scale mapped onto each codec. `Core\Compress` and `Core\Zip` share this
one rule.

| Codec | Range | Default (`null`) |
|---|---|---|
| `Gzip`, `Zlib`, `Deflate` | `0` to `9` | `6` |
| `Brotli` | `0` to `11` | `5`, with a 22-bit window |
| `Zstd` | `1` | `1` |

- `Core\Compress::compress(..., Codec $codec, ?uint $level = null)` and
  `Core\Compress::compressor(Codec $codec, ?uint $level = null)` take the level last, so every
  existing call compiles and writes the same bytes: each default is the level the codec ran at
  before the parameter existed. A compressor keeps its level in one more slot.
- `Core\Zip`'s level is deflate's range (`rule:core-classes/zip-is-written-as-a-stream`).
- **A level outside its codec's range throws `RuntimeError`** naming the codec and the range.
  Clamping would give a program a level it did not ask for.
- **Brotli's window stays 22 bits at every level**, so the level moves only the encoder's work and
  never the size of the window a decoder must hold.

**Zstd takes only `1`.** `ruzstd` is the Rust encoder this class uses, and its newest release
implements `Uncompressed` and `Fastest` only; `Default`, `Better` and `Best` are marked
unimplemented. `1` is `Fastest`. When `ruzstd` implements more levels, the range grows and no call
changes. `0` is not `Uncompressed`: in the reference tool `0` means the default level, and the same
number must not mean the opposite here.

**What a higher level costs.** A higher level is slower to encode: brotli 11 is about ten times
slower than brotli 5, for a few percent of size. That is the program's choice per call. Compression
already polls the request's deadline, so a slow level ends at the deadline like any other work. The
encoder's peak memory at brotli 5 and 11 and at deflate 1 and 9 is measured where the level is built
and recorded in `crates/nvs-stdlib/src/compress.rs`'s module doc, its owner
(`rule:programs/memory-priority`).

**Declined:**
- **A Novis scale such as `Fastest` and `Smallest`, mapped onto each codec.** It is a second
  vocabulary a programmer has to translate, and the mapping hides which codec level they get.
- **Clamping an out-of-range level.** A program asking for brotli 12 or gzip 11 has a bug, and a
  clamp hides it.
- **Zstd `0` as uncompressed.** The reference tool reads `0` as the default level.
- **The C `zstd` library for its full range of levels.** It stays declined for the security reason
  the workspace `Cargo.toml` gives beside `ruzstd`: a zstd frame reaching Novis is untrusted input,
  and the C library has a history of out-of-bounds reads.
