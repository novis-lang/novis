The sending limits of your mail provider, so that Novis keeps to them and the provider does not block
the account.

Each key is a whole number of at least 1, and every key is optional. `messages_per_second`,
`messages_per_minute`, `messages_per_hour` and `messages_per_day` count messages.
`recipients_per_second` to `recipients_per_day` count each address in `to`, `cc` and `bcc`. Each count
covers the last whole second, minute, hour or day. `connections` is the most connections the account
has open at once. Without it, the account has at most 4 connections in each server process.

When a limit is full, a send waits until it may send. It waits at most the `acquire` time of
`[mail.<name>.pool]`, which is 5 seconds by default. If the wait is longer, the send throws a
`Core\Mail\SendError` of kind `TryLater`.

When the server replies that the account is busy, every send of the account pauses for 5 minutes. A
second such reply soon after doubles the pause, up to one hour. After the pause, the account sends at
half its earlier speed. Then it sends a quarter faster each minute.

Only the person who runs the server sets these keys. A program can read them, but it cannot change
them. `[cache.shared]` is the shared store that all your servers use. With it, the servers count
together. Without it, each server process has its own count.
