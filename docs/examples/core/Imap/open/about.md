Opens a mailbox on an IMAP server (the usual protocol to read mail) and signs in. The server and
the sign-in are set in an `[imap.<name>]` block of `nvs.toml`. Your program passes only the name.

The block for a mail server has `host`, `user`, and `password` or `password_file`. The connection
always uses TLS (the encryption that `https` uses), so the password is never sent as plain text.
If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

The name must also be listed in `[capabilities.imap] connect`. Otherwise `open` throws a
`RuntimeError`. It throws an `IOError` when the server cannot be reached or does not accept the
sign-in.

For tests and local work, a block can use a folder on disk and no mail server. You write it as
`directory = "mailbox"`. Each subdirectory is a mail folder. Each `<uid>.eml` file in it is one
message. The number in the file name is its UID (its number in the folder).

**Good to know:** the connection closes when the request or the script ends.
