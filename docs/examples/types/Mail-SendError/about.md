The error `Core\Mail::send` throws when the mail server or the network fails.

`SendError` extends `IOError`, so a `catch (IOError $error)` block also catches it. Its `kind`
property says whether the same send can work later. `TryLater` means the server was busy or could not
be reached, and nothing was sent. `retryAfter` is then the time to wait, such as 5 minutes.
`Rejected` means the server refused the message, and it refuses it again until something changes.
`Unknown` means the connection ended after the whole message was sent and before the server replied.
The mail may have arrived.

`code` is the server's reply code, such as `451`, or `0` when there was no reply. `status` is the
detailed status, such as `4.7.1`, or `null`. `rejected` lists the addresses the server refused.

Part of the message is text that the mail server wrote. Each control character in that text, such
as a line break, is replaced with U+FFFD (`�`). So you can write the message to a log or a terminal
as it is.

**Good to know:** a queued job (a job in `Core\Queue`) reads `kind` and `retryAfter` without any code from you. After
`TryLater` it tries again after the wait. After `Rejected` or `Unknown` it stops at once. A
`SendError` that you create with `new` has the kind `Unknown` and no `retryAfter`.
