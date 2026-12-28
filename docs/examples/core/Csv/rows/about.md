Reads CSV data one record at a time, so the whole file never has to be in memory.

`Core\Csv::rows` reads from an open file, an uploaded file, `Core\Request::bodyStream()`, `bytes`,
or a list or loop that gives `bytes` pieces. Pass the file or the upload directly. Do not read it
into a variable first. You read the result with a `foreach` loop, and each step gives you one record
as an array of text fields. Only one record is kept at a time.

A file is read from its first byte. You can loop over the result only once. Set `header` to `true`
and the first record gives the column names. Every record after it uses those names as keys.

The `separator`, `quote` and `escape` options are the same as for `Core\Csv::parse`. Set `charset`
for a file that is not UTF-8, such as `Core\Charset::Windows1252`. Some files start
with a byte order mark, which is a few bytes that name the charset. It sets the charset for you.

**Good to know:** `Core\Csv::rows` does not close the file. Close it yourself when the loop is done.
One request may have only a limited number of files open, and the loop counts as one more open file.
At the limit, the call throws an `IOError`. The function that gives the
`bytes` pieces must not read records from the result of the same `Core\Csv::rows` call. That throws a
`LogicError`.
