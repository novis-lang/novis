Starts a zip archive that your program sends to the browser as a file to download.

`$name` is the file name the browser saves, such as `photos.zip`. `createForDownload` sends the
response headers at once. They include `Content-Type: application/zip` and a `Content-Disposition`
header with the name. Add each file with `add`. Each file is sent while it is compressed, so the
archive never has to fit in memory. Call `finish` at the end. It returns the size of the archive in
bytes.

The name may come from a visitor, and it may contain any character. A name cannot change the
other headers or add a new one. Some old browsers cannot read UTF-8 names. They get a name with `_` in
place of each character that is not ASCII. Each `"`, each `\` and each control character, such as a
line break, is also a `_` in that name.

**Good to know:** set any other response header before you call `createForDownload`. If the program
stops before `finish`, the browser gets a file that is cut off and cannot be opened. The error log
then names the download.

**The examples below** send a visitor's files, choose the content from the query string, and show what the
browser gets when the program stops early.
