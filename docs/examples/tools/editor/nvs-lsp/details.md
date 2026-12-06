The server also gives the outline of a file. A rename, move, inline or delete that would give code
that does not compile changes nothing. When the server starts on a project that did not change, it
checks no file.

When you stop working, the server gives memory back to the system. After 30 seconds with no edit
and no request, it frees the check results of each file that no open document uses. It also stops
its worker threads, the extra threads that check files in parallel.

After 10 minutes, the server frees the check results of every file. It keeps only the text of the
open documents. It saves the results on disk first, so the next change reads them back from there.

The checking is done by a second `nvs` process, which the server starts. The server ends the
checking process and starts a new one in three cases:

- After 10 minutes with no work. This happens only if you edited a file or the editor sent a
  request since the current checking process started.
- When the checking process uses too much memory while it does no work. The limit is the larger of
  two numbers: four times its memory at its first rest, and that memory plus 1 GB. This happens at
  most twice in one hour.
- When the checking process crashes. A request that was waiting returns an error, and the editor
  sends it again.

The new process reads the saved check results from disk. It checks again only the files that
changed. It gets the text of every open document from the server, so unsaved edits are kept.

If the checking process crashes three times in three minutes, the server does not start a new one
at once. The same file usually crashes it again. The server shows one error message. It waits until
you edit or save a file, and then it starts a new checking process. Until then, every request
returns an error.

Memory does not grow with use. After many edits, the server uses the same memory at rest as after
the first edit.
