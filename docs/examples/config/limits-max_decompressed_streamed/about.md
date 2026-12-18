The most bytes one streamed decompression may write in total.

A streamed decompression gives its output in chunks and does not keep it in memory. `Core\Zip::stream`
uses this limit for the one entry it gives. `Core\Zip::extract` uses it for the whole archive. The
spreadsheet reader reads a large sheet in chunks, and uses this limit for each sheet. When the output
passes the limit, the `foreach` loop or the call throws a `ParseError`. The default is `1G`.

Only the person who runs the server sets this value. A program cannot change it, so
`Core\Config::set` returns `false`. The value `false` or a value that is not a size gives the default,
so every streamed decompression has a limit.

A call's `$maxBytes` can lower this limit for that call, but not raise it.

`limits.max_decompressed` is the limit for a decompression that keeps its whole output in memory,
such as `Core\Zip::read`. This limit is never below `limits.max_decompressed`.

`limits.max_decompression_ratio` is the most bytes of output for each compressed byte. Each entry
must also stay under it.

**The examples below** stream one entry under the limit and one over it. Then they try to change the
limit.
