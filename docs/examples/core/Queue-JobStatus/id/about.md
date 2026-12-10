Returns the id of a background job, as a `Core\Queue\Id`. It is the same id that `Core\Queue::push`
returned when the job was added.

`Core\Queue::status` and `Core\Queue::jobs` both return a `Core\Queue\JobStatus`, and `id()` is
one of its methods. It is most useful with `jobs`. `jobs` lists jobs that your code did not push
itself, so you do not have their ids yet. `id()` gives the id of each listed job.

You can pass the id to `Core\Queue::status`, `Core\Queue::cancel`, `Core\Queue::delete` or
`Core\Queue::retry`. Each of them then acts on that job and on no other job.

The id is read once, when `status` or `jobs` is called. It stays the same after the job changes
state, and after the job is deleted.

**The examples below** show that the id is the one `push` returned. They cancel a listed job, and
run every failed job of a queue again.
