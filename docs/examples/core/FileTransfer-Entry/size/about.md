Returns the size of a file on the server, in bytes.

`$entry->size()` returns a `uint`, or `null`. A folder's size is `null`. The size is also `null` when
the server does not send it. Most servers send the size in the listing, so `size()` sends no extra
request to the server. Use `?? 0` or check for `null` before you calculate with it.

The entry keeps the size from the moment `list`, `walk` or `metadata` read it. When the file changes
after that, call `metadata` again for the new size.

You can use the size to continue an upload that stopped. Read the size with
`metadata($path)->size()`. Then call `append` to add the rest of the bytes to the end of the file.

**The examples below** print the size of each file in a folder, read the size before and after a
change, and continue an upload that stopped.
