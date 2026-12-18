Starts a compression that you give data in pieces, instead of all at once. You can use one of five
formats: `Gzip`, `Zlib`, `Deflate`, `Brotli` and `Zstd`.

The method returns a `Core\Compress\Compressor` object. Call `add` with each piece of data, and then
call `finish` once. `finish` returns the compressed bytes of everything you added. The result is the
same as `Core\Compress::compress` returns for all the pieces joined together.

`$level` sets the compression level. A higher level is slower and gives fewer bytes. Each format uses
the numbers of its own command-line tool, such as `gzip -9`. Leave it out to use the default:

| Format | Levels | Default |
|---|---|---|
| `Gzip`, `Zlib`, `Deflate` | `0` to `9` | `6` |
| `Brotli` | `0` to `11` | `5` |
| `Zstd` | `1` only | `1` |

A level outside this range throws a `RuntimeError` when you call `Core\Compress::compressor`.

**Good to know:** after `finish`, both `add` and `finish` throw a `RuntimeError`. Use this class when
your data arrives in pieces. Use `Core\Compress::compress` when you already have all of it.
