Returns how long a server asks you to wait before you call it again, as a `Core\Time\Duration`.
It reads the reply's `Retry-After` header. A server usually sends it with status `429` or `503`.

The header is a number of seconds, such as `120`, or a date, such as
`Wed, 21 Oct 2026 07:28:00 GMT`. For a date, the result is the time from now until that date. A
date in the past gives a duration of zero. The result is `null` when the header is missing, sent
twice, or not one of the two forms.

The queue does not read this header for you. To wait as long as the server asks, a queued job
throws `Core\Queue\TryLater` with the wait. The `??` operator gives a default wait when the reply has
no header:
`throw new Core\Queue\TryLater('busy', {after: $response->retryAfter() ?? Core\Time\Duration::minutes(1)})`.

**Good to know:** the examples use `Core\Test::answerHttp` to give fixed replies, so they run
without a network.
