Writes the end of a zip archive and returns the size of the archive in bytes.

You call `finish` once, after your last `add`. It writes the list of files that every zip archive
ends with. For `Core\Zip::createForFile`, the archive is written to a temporary file in the same
folder, and `finish` renames it to your path. A file that is already at that path is replaced. For
`Core\Zip::createForDownload`, `finish` ends the download.

After `finish`, both `add` and a second `finish` throw a `LogicError`. If writing or renaming fails,
`finish` throws an `IOError`. The temporary file is then deleted, and the file at your path is not
changed.

**Good to know:** if your program never calls `finish`, the temporary file is deleted, and nothing
appears at your path. A download that never reaches `finish` is cut off, and the error log names it.

**The examples below** show the size `finish` returns, an `add` after `finish`, and a second `finish`.
