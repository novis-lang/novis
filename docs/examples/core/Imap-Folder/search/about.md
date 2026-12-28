Finds messages in a folder and returns their UIDs, the oldest first. A UID is the number the server
gives each message in a folder.

Set one or more options, and `search` returns the messages that match all of them. `unseen: true`
finds the messages that are not read yet. `since` and `before` take a `Core\Time\Date`. `since`
includes that day, and `before` does not. `from` finds the messages whose `From` header contains the
text. `subject` finds the messages whose subject contains the text. Upper and lower case do not matter.
`limit` returns at most that many UIDs. With no option, `search` returns every message in the folder.
If `limit` is less than 1, or `from` or `subject` is longer than 8 KiB, `search` throws a
`RuntimeError`.

Pass each UID to `fetch` to read the message, or to `move`, `markSeen` or `delete` to change it.

**Good to know:** `search` does not mark the messages as read.

For tests and local work, an `[imap.<name>]` block in `nvs.toml` can have a `directory` setting. The
mailbox is then a folder on disk, and there is no mail server. For such a mailbox, `since` and `before`
use the `Date` header of each message. A message whose date cannot be read matches neither `since` nor
`before`.
