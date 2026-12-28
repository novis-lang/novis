Opens one folder of the mailbox, such as `INBOX`, and returns it as a `Core\Imap\Folder`.

You search, read, move, flag and delete messages through the folder. Pass a name that `folders`
returns. `INBOX` exists on every server. If the folder does not exist, `folder` throws an
`IOError`.

You can open several folders of the same mailbox and use all of them. You do not need to close one
before you use another. A UID is the number the server gives each message in a folder. It belongs to
one folder, so UID 1 in `INBOX` and UID 1 in `Sent` are two different messages.

**Good to know:** the mail server always reads the whole name as a folder name. So a name from outside
your program cannot add a second command for the server. A name longer than 8 KiB throws a `RuntimeError`.

For tests and local work, an `[imap.<name>]` block in `nvs.toml` can have a `directory` setting. The
mailbox is then a folder on disk, and there is no mail server. For such a mailbox, an empty name
throws a `RuntimeError`. So does a name with `/`, `\`, `:` or a control character. A name that ends
with a dot or a space throws one too.
