Returns the time a file or folder on the server was last changed.

`$entry->modifiedAt()` returns a `Core\Time\Instant`, or `null` when the server does not send the
time. Most servers send it in the listing, so reading it costs no extra request. Check for `null`
before you compare the time. `$entry->modifiedAt()?->toIso()` calls `toIso` only when the time is
not `null`. Otherwise the result is `null`.

An SFTP server sends the time in whole seconds. An FTP server sends whole seconds or milliseconds.
`setModifiedAt` on the connection changes the time of a file.

The entry keeps the time from the moment `list`, `walk` or `metadata` read it. When the file changes
after that, call `metadata` again for the new time.

**The examples below** set and read the time of a file, check for a missing time, and find the
files that changed since a job's last run.
