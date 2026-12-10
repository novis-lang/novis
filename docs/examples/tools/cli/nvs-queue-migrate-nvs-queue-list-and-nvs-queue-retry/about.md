`nvs queue migrate` creates the tables of the job queue. `nvs queue list` prints the jobs of a queue
that are in one state, and `nvs queue retry` runs a dead job again.

A dead job is a job that used all its attempts. Run `nvs queue migrate` once before the first job,
and again after you update Novis. The server does not create the tables itself. All three commands
read the configuration and use the database that `[queue] connection` names.

`nvs queue list --state dead` prints one line for each job: its id, its attempts of its maximum, and
the first line of its last error. A control character or a right-to-left mark in the error prints as
an escape, so the error cannot change your terminal. `nvs queue retry <id>` sets the attempts of the
job to zero. It exits with `1` when the queue has no dead job with that id.

**Good to know:** A program does the same with `Core\Queue::jobs` and `Core\Queue::retry`. It needs
the `queue.purge` capability for the queue. The commands need no capability.
