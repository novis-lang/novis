`nvs queue migrate` creates the tables of the job queue. `nvs queue list` prints the jobs of a queue
that are in one state, and `nvs queue retry` runs a dead job again.

A dead job is a job that used all its attempts. Run `nvs queue migrate` once before the first job,
and again after you update Novis. The server does not create the tables itself. All three commands
read the configuration and use the database that `[queue] connection` names.

`nvs queue list --state dead` prints one line for each job. The line has the id, the attempts used
and the maximum attempts, for example `5/5`. It also has the first line of the last error.

An error can contain special characters that change your terminal, such as a color code. Text that
changes the reading direction is one more example. `list` prints each of these characters as a code,
such as `\u{1b}`. So the error cannot change your terminal.

`nvs queue retry <id>` moves the dead job back to the queue, so a worker runs it again. Its attempts
start again at zero. It exits with `1` when the queue has no dead job with that id.

**Good to know:** A program does the same with `Core\Queue::jobs` and `Core\Queue::retry`. It needs
the `queue.purge` capability for the queue. The commands need no capability.
