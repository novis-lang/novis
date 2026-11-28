Sets the permissions of a file on the server. The mode is the Unix permission bits, written in
octal (base 8). `0o644` means that the owner can read and write the file, and everybody else can only
read it. The mode goes from `0o0` to `0o7777`. A larger mode throws a `RuntimeError`.

SFTP sends `SETSTAT`. FTP and FTPS send `SITE CHMOD`. When an FTP server does not support that
command, `setPermissions` throws an `IOError` that names it.

A `directory` block sets the permissions of a file only. Windows has no Unix permission bits, so
there only the owner's write bit is used. Without it, the file is read-only.

`setPermissions` throws an `IOError` when the file does not exist, or when the server does not allow
the change. A path that starts with `/`, or has a `..` part, a CR or an LF, throws a
`RuntimeError`. Then nothing is sent.

`metadata($path)->permissions()` returns the permissions of a file. It is `null` when the server does
not send them, and on Windows.
