`Core\IO::walk` reads a folder tree one folder per step while the `foreach` over it runs, and gives
one `Core\IO\Entry` per entry, depth-first, with each folder's entries in name order. The call reads
the start folder through the read door, so a start folder that is missing, denied or not a folder
throws at the call. Every later folder is read when the walk reaches it.

**The order is depth-first, and each folder is read whole when the walk reaches it.** The walk gives
an entry, then, if it is a folder, everything under it, then the entry's next sibling. Siblings come
in the order `rule:core-classes/io-a-listing-shows-what-the-program-may-read` gives a listing. A
folder is read, sorted and filtered in one listing, and its handle is closed before the walk gives
its first entry, so no folder handle is open between two steps. A `break` reads no further folder.
A folder that fails to read inside the walk throws `IOError` at the step that reaches it.

**A walk is a stream, and a stream is read once.** `Core\IO\Walk` is its own iterator, with
`iterate()`, `advance()` and `current()`, as `Core\Csv\Rows` is. A second loop over the same value
goes on where the first stopped, and after the end it gives nothing, as every `Core` stream does.

**An entry knows its kind from the listing.** `Core\IO\Entry` has `path()`, the start folder as the
program wrote it joined by `Core\Path::join`'s rules, `relativePath()`, written with
`Core\Path::SEPARATOR`, and `name()`, the last part. `isFile()`, `isDirectory()` and `isLink()` come
from the listing's own kind, with no `stat`. A link, or a junction on Windows, is `isLink()` and
neither of the others, and the walk never enters it. A device, socket or pipe is none of the three.
The strings are not tainted, for the reason `list`'s names are not: the program chose the folder,
and the names are what the granted tree holds.

**A walk stays in the task that started it.** Its stack of listings is filed on the request with
`Ctx::hold_open_reader`, so `Core\IO\Walk` is a host handle: the stack is freed when the program
lets go of the value after a `break` or a throw, and the value is not written to bytes. A
`Core\IO\Entry` is plain data and crosses tasks. `Core\Csv\Rows` makes the same trade.

- **What it spends:** the sorted listings of the folders on the current path, each asked of the
  request's memory limit as one listing is. That is O(depth × folder size), and not O(tree). One
  object per entry while the program holds it: the shared start folder, the relative path and the
  kind. `path()` builds its string when it is called.

**Declined:**

- **Holding the whole tree, as one array read at the call.** Its memory grows with the tree, and a
  `break` after the first match has already read every folder.
- **Following links.** A link can lead out of the granted tree, or back up into it.
- **`maximumDepth`.** `list` is depth one, and a deeper limit is rare. It would be a second way to do
  what `list` does.
- **Size and modified time on `Core\IO\Entry`.** On Linux they need a `stat`, and on Windows the
  listing has them, so the cost would differ by platform. `Core\IO::metadata($entry->path())` gives
  them.
- **Walking folders in parallel inside `walk`.** `Core\Task::map` with `limit` over the entries is
  the way.
- **Skipping a folder that vanished during a walk.** It would hide a real change. The walk throws.
- **A walk that crosses tasks.** Its key means nothing in another request's table.
- **Reading a folder off the request core.** Every disk call runs on the core, and
  `rule:http-server/session-expiry-belongs-to-the-store`'s Declined list keeps a local-file call there
  until a measured program waits on it. A streamed walk already splits the work into one step per
  folder.
