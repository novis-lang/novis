The most bytes one streamed decompression may write in total.

A streamed decompression gives its output in chunks and does not keep it in memory. `Core\Zip::stream`
uses this limit for the one entry it gives. `Core\Zip::extract` uses it for the whole archive. The
spreadsheet reader uses it for a large sheet. When the output passes the limit, the loop throws a
`ParseError`. The default is `1G`.

Only the person who runs the server sets this value. A program cannot change it, so
`Core\Config::set` returns `false`. The value `false` or a value that is not a size gives the default,
so every streamed decompression has a limit.

**Good to know:** a call's `$maxBytes` can lower this limit for that call, but not raise it. The limit
is never below `limits.max_decompressed`. Each entry must also stay under
`limits.max_decompression_ratio`.

**The examples below** stream one entry under the limit and one over it. Then they try to change the
limit.
