Makes data smaller by compressing it, and returns the result as `bytes`.

The data can be a `string` or a `Core\Bytes::Source`: `bytes`, an open file, an uploaded file or the
request body. It can also be a `Core\Bytes::Chunks`: a list or a loop that gives `bytes` pieces. An
open file is read one piece at a time, so the whole file is never in memory.

You choose the format with `Core\Compress::Codec`. Pick `Gzip` when the result is sent over a
network, because every browser understands it. `Core\Compress::decompress` reads the result back with
the same format.

`$level` sets the compression level. A higher level takes longer and makes the result smaller. The
numbers are those of each format's command-line tool, such as `gzip -9`. `null` uses the default:

| Format | Levels | Default |
|---|---|---|
| `Gzip`, `Zlib`, `Deflate` | `0` to `9` | `6` |
| `Brotli` | `0` to `11` | `5` |
| `Zstd` | `1` only | `1` |

The `Zstd` encoder in Novis has only one level. A level outside the range throws a `RuntimeError`.

**Good to know:** a very short value can get longer, because every format writes a small header.
