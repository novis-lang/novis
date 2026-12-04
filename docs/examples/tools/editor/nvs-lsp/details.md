When you stop working, the server gives memory back to the system. After 30 seconds with no edit
and no request, it frees the check results of each file that no open document uses. It also stops
its worker threads, the extra threads that check files in parallel.

After 10 minutes, the server frees the check results of every file. It keeps only the text of the
open documents. It saves the results on disk first, so the next change reads them back from there.

Memory does not grow with use. After many edits, the server uses the same memory at rest as after
the first edit.
