Makes data smaller by compressing it, in one of five widely used formats.

The data can be a `string`, `bytes`, an open file, an uploaded file, `Core\Request::bodyStream()`,
or a list or loop that gives `bytes` pieces. A file is read one piece at a time, so it is never in
memory as a whole.

You choose the format with `Core\Compress::Codec`. Pick `Gzip` when the result is sent over a
network, because every browser understands it. The result is `bytes`, and
`Core\Compress::decompress` reads it back with the same format.

`$level` sets the compression level. A higher level is slower and gives fewer bytes. Each format
uses the numbers of its own command-line tool, such as `gzip -9`. `null` uses the default:

| Format | Levels | Default |
|---|---|---|
| `Gzip`, `Zlib`, `Deflate` | `0` to `9` | `6` |
| `Brotli` | `0` to `11` | `5` |
| `Zstd` | `1` only | `1` |

A level outside its range throws a `RuntimeError` that names the range.

**Good to know:** a very short value can get longer, because every format writes a small header.
