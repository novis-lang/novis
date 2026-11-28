Returns the size of a file on the server, in bytes.

`$entry->size()` returns a `uint`, or `null`. It is `null` for a folder. It is also `null` when the
server does not send the size. Most servers send it in the listing, so reading it
costs no extra request. Use `?? 0` or check for `null` before you calculate with it.

The entry keeps the size from the moment `list`, `walk` or `metadata` read it. When the file changes
after that, call `metadata` again for the new size.

The size is useful to continue an upload that stopped: `append` the bytes after
`metadata($path)->size()`.

**The examples below** print the size of each file in a folder, read the size before and after a
change, and continue an upload that stopped.
