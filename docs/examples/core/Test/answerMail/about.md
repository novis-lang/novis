`Core\Test::answerMail()` makes the next `Core\Mail::send` in a test fail with a reply from the mail
server.

You give it the line the server replies, such as `451 4.7.1 Try again later`. The next send throws
the `Core\Mail\SendError` that a real server's reply gives. A reply code from `400` to `499` (a
`4xx` code) gives the kind `TryLater`. A code from `500` to `599` (a `5xx` code) gives `Rejected`.
You can also pass `lost: true` and an empty reply. The connection then closes before the server
replies. The kind is `Unknown`. The failed mail is not in `Core\Test::sentMail`.

Each call adds one reply, and each send uses the oldest reply that is left. When no reply is left,
sends are kept in `sentMail` again. Each test starts with no replies.

**Good to know:** a reply that asks the sender to slow down also pauses the mail account for the
rest of the test, as it does in production. That is a `421` or `451` reply, or a `4xx` reply with a
status that starts with `4.7.`. Every later send in that test throws `TryLater` at once. Another
`4xx` reply, such as `452` for a full mailbox, fails that one send only. `answerMail`
runs only under `nvs test`. Anywhere else, it throws a `LogicError`.

**The examples below** show a busy server, a reply for each kind, and a sign-up that still works
when the welcome mail fails.
