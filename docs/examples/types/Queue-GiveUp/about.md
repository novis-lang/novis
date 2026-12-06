The error a queued job throws to stop: the queue does not run the job again.

Throw it when the job can never work, for example because the customer account it needs was
deleted. The queue does not use the attempts that are left. It moves the job to the dead-letter
table at once. This table keeps each failed job with its errors, so a person can look at it.
For this job, `Core\Queue::status` then gives the state `Dead`, and the class of the last error is
`Core\Queue\GiveUp`.

Throw `Core\Queue\TryLater` instead when the same job will work later. Any other error runs the job
again after the queue's normal wait, until the job has used all its attempts.

**Good to know:** outside a queued job, `GiveUp` is an ordinary `RuntimeError`. Like every error, it
can keep the error that caused it in its `previous` property.

**The examples below** stop a job for a deleted account, and then choose between `TryLater`,
`GiveUp` and a normal error from an HTTP status code.
