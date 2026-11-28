Sets the permissions of a file on the server. The mode is the Unix permission bits, written in
octal (base 8). `0o644` means that the owner can read and write the file, and everybody else can only
read it. The mode goes from `0o0` to `0o7777`. A larger mode throws a `RuntimeError`.

SFTP sends `SETSTAT`. FTP and FTPS send `SITE CHMOD`. When an FTP server does not support that
command, `setPermissions` throws an `IOError` that names it.

A `directory` block changes the permissions of a file. For a folder, it throws an `IOError`. Windows
has no Unix permission bits, so there a `directory` block uses only the bit `0o200`. Without this
bit, the file is read-only.

`setPermissions` throws an `IOError` when the file does not exist or the server does not allow the
change. A path throws a `RuntimeError` when it starts with `/` or has a NUL, CR or LF character. A
part of the path between two `/` that is empty or `..` also throws. Then nothing is sent.

`metadata($path)->permissions()` returns the permissions of a file, or `null` when the server does
not send them. On Windows, a `directory` block always gives `null`.
