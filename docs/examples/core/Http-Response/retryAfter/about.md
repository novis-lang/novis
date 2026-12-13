Returns how long a server asks you to wait before you call it again, as a `Core\Time\Duration`.
It reads the reply's `Retry-After` header. A server usually sends it with status `429` or `503`.

The header is a number of seconds, such as `120`, or a date, such as
`Wed, 21 Oct 2026 07:28:00 GMT`. Two older date forms also work:
`Wednesday, 21-Oct-26 07:28:00 GMT` and `Wed Oct 21 07:28:00 2026`.

For a date, the result is the time from `Core\Time::now()` until that date. In a test with
`#[Test(at: ...)]`, that is the test's fixed time. A date in the past gives a duration of zero.
The result is `null` when the header is missing, sent twice, or has another form.

The queue does not read this header for you. A queued job throws `Core\Queue\TryLater` with the
wait:
`throw new Core\Queue\TryLater('busy', {after: $response->retryAfter() ?? Core\Time\Duration::minutes(1)})`.

The examples use `Core\Test::answerHttp` to give fixed replies, so they run without a network.
