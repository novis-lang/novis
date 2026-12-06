Gives the time when the last failed attempt of a job started.

`Core\Queue::status($id)->lastError()` returns a `Core\Queue\AttemptError`, or `null` when no
attempt has failed yet. `startedAt()` returns a `Core\Time\Instant`: one moment in time, with no
time zone. The worker saves this time with every failed attempt, to the millisecond.

The time is when the attempt started, not when it failed. A job that ran for ten minutes and then
threw an error has a `startedAt()` ten minutes before the failure.

To show the time to a person, pass a time zone to `in()`. It returns the date and the hour on the
clock of that zone. To see how long ago the attempt started, use `since()` with another instant.

**The examples below** print the start of the last failed attempt, show it in two time zones, and
warn when a job still fails more than an hour after it was pushed.
