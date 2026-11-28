Returns the Unix permission bits of a file or folder on the server, such as `0o644`.

The bits say who can read, write and run the file. They are written as an octal number (base 8),
such as `0o640`, with three digits. The first digit is for the owner, the second for the group, and
the third for all other users. Each digit adds 4 for read, 2 for write and 1 to run. `0o640` means that the owner can read and write, the group can read, and others can do
nothing.

`$entry->permissions()` returns a `uint`, or `null` when the server does not send the bits. Some
servers send none. A `directory` block on Windows also returns `null`,
because Windows has no permission bits. Check for `null`, or use `??` with a value that is safe for
your program.

`setPermissions` on the connection changes the bits.

**The examples below** read the bits of a file one digit at a time, check that other users cannot
write a file, and copy a file with its permissions.
