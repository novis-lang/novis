`Core\Test::answerMail()` makes the next `Core\Mail::send` in a test fail with a reply from the mail
server.

You give it the line the server replies, such as `451 4.7.1 Try again later`. The next send throws
the `Core\Mail\SendError` that this reply gives in production. A code from `400` to `499` gives the
kind `TryLater`, and a code from `500` to `599` gives `Rejected`. With `lost: true` and an empty
reply, the connection closes before the server replies, and the kind is `Unknown`. The failed mail
is not in `Core\Test::sentMail`.

Each call adds one reply, and each send uses the oldest reply that is left. When no reply is left,
sends are kept in `sentMail` again. Each test starts with no replies.

**Good to know:** a `4xx` reply also pauses the mail account for the rest of the test, as a busy
server does in production. Every later send in that test throws `TryLater` at once. `answerMail`
runs only under `nvs test`. Anywhere else, it throws a `LogicError`.

**The examples below** show a busy server, a reply for each kind, and a sign-up that still works
when the welcome mail fails.
