A door that opens a file resolves its path once, checks the grant on that resolved path as it is
written, and opens it one level at a time from the root, each level from the handle of the one above
it, following no link. Checking a path and then opening it by name resolves it twice, and a folder
replaced by a link between the two is followed outside the grant. A resolved path names no link, so a
link the walk meets was planted after the check, and the call fails with an `IOError` and touches
nothing beneath it.

The write doors are `capability::create`, `capability::write`, `capability::create_dir`, the writing
modes of `capability::open`, the destination of `capability::copy` and both ends of
`capability::rename`, and `Core\IO`'s writes, `Core\Storage::put` and `Core\Zip::extract` reach the
filesystem through them. The read doors are `capability::open_read`, the reading mode of
`capability::open` and the source of `capability::copy`, and `Core\IO`'s reads, `Core\Storage::get`,
`Core\Response::sendFile` and a multipart file part sent by `Core\Http` reach the filesystem through
them. The removal doors are `capability::remove_file` and `capability::remove_dir`, and the doors
that read what a path is are `capability::metadata`, `capability::metadata_if_present`,
`capability::exists` and `capability::read_dir`. `Core\IO`'s removals, sizes, kinds, `exists`,
`list` and `walk`, `Core\Storage`'s `get`, `delete` and `list`, and `Core\Response::sendFile`'s
size reach the filesystem through them. An extension's `wasi:filesystem` checks a path against its
instance's preopens (`rule:security/extension-grants-are-an-intersection`) and then opens a file,
creates a folder, renames, removes, reads metadata or lists through the same walk, which
`nvs_runtime::guest_files` exposes to it with no grant check of its own. It refuses the reserved folders alone (`rule:config/a-reload-command-checks-now-and-waits`). A read creates nothing, and a read-write handle checks `fs.read` and `fs.write` on the one resolution. A rename resolves the folder above each end and keeps the last name as
written, because it moves or replaces that name: a link there is the entry renamed, never its target,
and the grant is checked on the entry. A removal does the same with its one end, so a link there is
the entry removed. A stat and a listing open the entry itself, or the folder, beneath the folder above,
and read it from that handle. A link at a stat's last name led nowhere when the path was resolved, or
was planted after, so it is not followed and the stat finds nothing there. A listing reads each
entry's kind without following a link. A missing folder is created by the same walk, one level at a time. On Unix a level is `openat` or
`mkdirat` with `O_NOFOLLOW`; on Windows it is `NtCreateFile` with the folder above as its root, and a
level whose reparse tag is a name surrogate — a symbolic link or a junction — is refused. A reparse
point that is not a name surrogate, such as a cloud placeholder, is a real folder and is walked.

An open that only reads asks for the whole path in one call that refuses a link at every level: `openat2`
with `RESOLVE_NO_SYMLINKS` on Linux, `O_NOFOLLOW_ANY` on macOS, and on Windows `NtCreateFile` with
`OBJ_DONT_REPARSE` from the volume's root. Where that call fails for any reason but a missing file, the
walk opens the file or gives the error. So a system without the call has the walk, and no system follows
a link.

A static mount resolves the path of a request and checks that it is under the mount's root
(`rule:http-server/a-request-resolves-in-five-steps`). It opens that resolved path the same way
(`nvs_runtime::host::open_resolved`), so a folder of the root that a link replaced after the check gives
a `500` and not the file behind the link. A link that was there at the check is judged by where it leads.

`Core\Response::sendFile` checks at the call and the file is opened after the handler returns. The
completion carries the resolved path beside the written one (`nvs_runtime::host::FileBody`), and the
server, `nvs run --request` and `Core\Test::request` open that path through the same walk. The media
type is still read from the written name. A trace and a profile are created through the walk too, on
the path `capability::resolve_for` checked, and so is each part file of a profile.

`Core\Db::open` gives SQLite the resolved path, and SQLite opens files by name and takes no handle. So
its file system (`crates/nvs-db/src/sqlite/files.rs`) opens the database, its journal and its
write-ahead log only where the path has no link in it at that moment, and compares the path and the open
database once more after the open. Whoever replaces the folder twice during that one open, at the right
two moments, is not stopped. That bound is SQLite's, and only the socket doors on macOS have one like it. A `[db.<name>]` block's
path is the operator's and may lead through links.

`Core\Net::connectLocal` and `Core\Net::listenLocal` check `net.local` on the resolved path, and the
system calls of a socket take a name and no handle. On Linux the walk opens the socket's entry, or the
folder a new socket goes into, and the call gets that handle's name under `/proc/self/fd`. A system with
no `/proc` gets an `IOError`. macOS has no such name, so there the path is walked before and after the
call, and a different entry closes the socket before the program has it. Whoever replaces the path and
puts it back during that one call is not stopped, and a socket file created behind a planted link stays
there. The socket of a `[db.<name>]` or a `[cache.shared]` block is the
operator's path and may lead through links.

`Core\Process::run` and `spawn` check `process.exec` on the resolved path and start the program by that
path, so a link on the written path that changes after the check changes nothing. The operating system
starts a program by its name and takes no handle, so a folder of the resolved path itself may still be
replaced. That gives nothing: whoever can replace a folder under the grant can put any program there. On
Unix the child still reads the written path as its first argument, because a program such as BusyBox
chooses what it does by that name. Windows has no separate place for it, so a program there reads the
resolved path. Windows also adds `.exe` to a path without it, and where that file is a link, the grant is
asked about its target.

A link that already exists when the door is called is unchanged in meaning: the resolution follows it,
the grant is checked on its target, and the walk opens the target. Only a link that appears between the
check and the open is refused.

The grant is asked about the resolved path as written, never resolved again inside the check, because a
second resolution could see a different path than the one the walk opens. On Windows an overwrite
opens the existing file without emptying it, refuses it if it is a link, and only then sets its length
to zero, so a link is never emptied. A folder the process may search but not list is walked on Linux,
where a level is opened `O_PATH`; on every other platform it fails the walk. A volume mount point
inside a granted tree on Windows has a name-surrogate tag, so the walk refuses it unless the resolved
path is spelled through its volume.

An open for reading costs one open, and on Windows two and one attribute read. The walk costs one open
per level of the path, the count the operating system's own lookup makes, plus one attribute read per
level on Windows. A stat costs one more open than `stat(2)` would, for the
entry's own handle, and a listing one more for reopening the folder to read it. On Windows a listed
reparse point is opened once more to read its tag.

- **Memory:** nothing past the call for an open, a removal or a stat: every handle but the deepest is
  closed as soon as the next one is open. A listing is read whole, one name and one kind per entry,
  and is kept until the caller drops it, where `std::fs::read_dir` read it lazily. Every caller
  collected the names already.

**Declined:**

- **Moving into the folder on macOS and using a relative name.** The per-thread way to do that is not in
  the system's documented interface, and the name itself could still be a link.
- **The walk for `script.spawn`.** Whoever can replace a folder of the granted tree with a link can also put
  any script there, so the link gives them nothing more.
- **Starting a program from a handle,** with `execveat` on Linux. A script with a `#!` line then gets a
  path under `/dev/fd` as its name, `std` would have to fork the whole process for it, and neither macOS
  nor Windows has such a call.
- **A file system of our own for SQLite, down to the locks,** which would open through the walk. It
  would replace the most tested part of SQLite to close a window of a few system calls.
- **The walk for `Core\Zip::extract` alone.** Its per-folder comparison against the destination left
  the moment between the last comparison and the create, and did nothing for `Core\IO`'s own writes.
- **Keeping the window and stating it as a bound.** A folder swapped for a link would still send a
  write outside the grant.
- **`openat2` for the calls that write, create, rename or remove.** They need the handle of the folder
  above the name, or create a level on the way, and the walk already gives the same guarantee.
- **Anchoring the walk at the granted root** instead of the filesystem root. It would refuse a link
  inside a granted tree that points to another place in the same tree, which a write may follow.
