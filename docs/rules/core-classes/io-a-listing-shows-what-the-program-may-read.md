Every folder listing a program gets, from `Core\IO::list`, from each folder `Core\IO::walk` reads
and from every other `Core` member that lists a folder, is sorted by the bytes of each UTF-8 name
and leaves out every entry the read door would refuse. Both happen once per folder in the listing
door, `capability::read_dir`, so every caller gets them.

**The order is the bytes of the name, on every platform.** There is no locale and no case folding,
so `B.txt` comes before `a.txt` on Linux, macOS and Windows alike. The operating system's own order
differs by file system and by platform, and a program that printed it gave a different answer on
each one.

**An entry the program may not read is not in the listing.** For each entry the door asks the
question the read door asks, with no message built: the grant, the context's temporary folders, the
program's own files and the data folder's reserved `cache/` and `run/`. It asks it on the entry's
resolved path, which is the folder joined to the name, or for a link the link's target. That covers
files and folders. Under a server's default grant `.env`, `.git` and `nvs.toml` are not listed, and
`walk` never opens a folder the program could not read. The start folder itself still goes through
the door, so a folder the program may not read throws `RuntimeError` where the scan starts, and a
wrong grant is loud.

**Hidden entries are listed by the grant, never by an option.** A CLI program with no written
`fs.read` sees every name. A server program sees a name that starts with `.` once its grant covers
it: `read = ["."]` under `[capabilities.fs]` replaces the default whole
(`rule:config/no-configuration-file-is-a-complete-configuration`), and it covers the app folder's
dot names.

- **What it spends:** O(n log n) name comparisons per folder, beside its one listing. On a scoped
  grant, one grant comparison per entry and one resolution per link. Where `fs.read` is every path
  and the process has no data folder, no entry is asked anything.
- **Its time is bounded.** A visitor may fill a folder, such as one of uploads. So the request's
  deadline is read once per entry as the folder is read, and once more as the entry is asked for its
  grant. The sort has no poll, because the memory limit bounds the number of names.

**Declined:**

- **A `hidden` option on `list` or `walk`.** It would list names the program may not read, and on
  Windows "hidden" is a file attribute, not a leading dot. The grant is the switch.
- **Listing names the program may not read, and throwing when it opens one.** The default
  configuration's first scan of the app folder would then fail.
- **The operating system's order, with `Core\Arr::sort` for a caller who needs another.** The same
  program printed a different listing on each platform.
- **A locale-aware or case-folded order.** It differs by machine, and the byte order is the one every
  platform can give.
