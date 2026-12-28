Adds a flag to one message. A flag is a label on the message that every mail program can read. You
name the message by its UID (the number the server gives each message in a folder).

The standard flags are `\Flagged` (a star or a red flag in most mail programs), `\Answered`,
`\Draft` and `\Seen`. You can also use your own label, a keyword such as `$Paid` or `Invoice`. A
keyword may start with `$`, but it does not have to. If the message has the flag already, nothing
changes. `unflag` removes a flag again.

A keyword has at least one character and at most 255 bytes. It has only ASCII characters. It cannot
have a space, a control character or any of the characters `(){%*"\]`. A keyword that breaks one of
these rules throws a `RuntimeError`.

**Good to know:** only the four standard flags may start with `\`. Any other flag that starts with
`\`, such as `\Deleted`, throws a `RuntimeError`. To delete a message, call `delete`. It deletes only
the message you name.
