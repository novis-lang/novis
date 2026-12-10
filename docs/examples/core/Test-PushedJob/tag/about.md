`tag()` returns the tag of a job, or `null` if the job has no tag. In a test,
`Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for each job, and `tag()` is one of its
methods.

A tag is a name for a group of jobs, such as all jobs of one import. Your program gives it with the
`tag` option of `Core\Queue::push`. Many jobs can have the same tag. Later, `Core\Queue::purge` can
delete all jobs with one tag.

Use `tag()` to check that each job of a group has the tag of that group. A job without the right tag
is not deleted with its group.

**The examples below** show the jobs of one import, a job without a tag, and the jobs that a
newsletter command adds.
