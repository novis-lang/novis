Starts a zip archive that your program sends to the browser as a file to download.

`$name` is the file name the browser saves, such as `photos.zip`. The response gets the type
`application/zip`, and the headers are sent at once. Add each file with `add`. Each file is sent
while it is compressed, so the archive never has to fit in memory. Call `finish` at the end. It
returns the size of the archive in bytes.

The name may come from a visitor. Every character is allowed, and the header always stays one valid
line. A browser that can read UTF-8 names saves the name exactly as you wrote it.

**Good to know:** set any other response header before you call `createForDownload`. If the program
stops before `finish`, the browser gets a file that is cut off and cannot be opened. The error log
then names the download.

**The examples below** send a visitor's files, build a download from a query, and show what the
browser gets when the program stops early.
