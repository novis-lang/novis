Returns the id of a background job. The id is a `Core\Queue\Id`, a value that names exactly one
job. It is the same id that `Core\Queue::push` returned when the job was added.

`Core\Queue::status` and `Core\Queue::jobs` both return a `Core\Queue\JobStatus`. A `JobStatus`
describes one job: its state, its attempts and its errors. The state says if the job is waiting,
running, finished, failed or cancelled. `id()` is one of the methods of `JobStatus`.

`id()` is most useful with `jobs`. `jobs` also lists jobs that other code added, for example another
request. Your code does not have the ids of those jobs. `id()` gives the id of each listed job.

You can pass the id to `Core\Queue::status`, `Core\Queue::cancel`, `Core\Queue::delete` or
`Core\Queue::retry`. These functions change only the job with that id.

The id is read once, when `status` or `jobs` is called. It does not change when the state of the job
changes. It also stays the same after the job is deleted.

**The examples below** show that the id is the one `push` returned. They cancel a listed job, and
run every failed job of a queue again.
