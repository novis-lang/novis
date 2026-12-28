Opens a mailbox on an IMAP server (the usual protocol to read mail) and signs in. The server and
the sign-in are set in an `[imap.<name>]` block of `nvs.toml`. Your program passes only the name.

The block for a mail server has `host`, `user`, and `password` or `password_file`. The connection
always uses TLS (the encryption that `https` uses), so the password is never sent as plain text.
The name must also be listed in `[capabilities.imap] connect`. Otherwise `open` throws a
`RuntimeError`. If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

A block can also be a `directory` block (a folder on disk that works like a mailbox, for tests and
local work). You write it as `directory = "mailbox"`. Each subdirectory is a mail folder. Each
`<uid>.eml` file in it is one message. The number in the file name is its UID, the number the
server gives each message in a folder. The examples on this page use such a block.

When your program runs as a web server, one request can have at most 4,096 files, connections and
pipes open. The limit is lower where the operating system allows only a small number of open files.
Each open mailbox adds one to this number, also with a `directory` block. If the request is at the
limit, `open` throws an `IOError`.

**Good to know:** the connection closes when the request or the script ends. You do not close it
yourself.
