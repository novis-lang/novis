`runAt()` returns the time at which a job may start, as a `Core\Time\Instant`. It is the `runAt`
option that your program gave to `Core\Queue::push`. If the push had no `runAt` option, it is the
time of the push. `Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for each job, and
`runAt()` is one of its methods.

A test with `#[Test(at: …)]` has a fixed clock. The time of the push is then a time on that clock,
and `Core\Test::advance` moves it. So `runAt()` returns the same value on every run of the test.

Use `runAt()` to check that your program plans a job for the right time, such as a reminder before
an appointment. No job runs in a test, so the test does not wait for that time.

**The examples below** show a reminder 24 hours before an appointment, an order job that may start
at once on a fixed clock, and a trial that a request ends after 14 days.
