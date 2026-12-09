`Core\Test::answerMail()` makes the next `Core\Mail::send` in a test fail with a reply from the mail
server.

You give it the reply line of the server, such as `answerMail('451 4.7.1 Try again later')`. The next send throws
the `Core\Mail\SendError` that a real server's reply gives. A `4xx` reply code gives the kind
`TryLater`, and a `5xx` code gives `Rejected`. `answerMail('', {lost: true})` closes the connection
before the server replies, and the kind is `Unknown`. The failed mail is not in
`Core\Test::sentMail`.

Each call adds one reply, and each send uses the oldest reply that is left. Each test starts with no
replies.

**Good to know:** a reply that asks the sender to slow down pauses the mail account for the rest of
the test, as it does in production. That is a `421` or `451` reply, or a status that starts with
`4.7.`. A paused account sends nothing: every later send in that test throws `TryLater` at once. Another `4xx` reply, such as
`452` for a full mailbox, fails that one send only. `answerMail` runs only under `nvs test`.
