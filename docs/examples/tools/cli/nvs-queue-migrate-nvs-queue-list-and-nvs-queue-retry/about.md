`nvs queue migrate` creates the tables of the job queue. `nvs queue list` prints the jobs of a queue
that are in one state, and `nvs queue retry` runs a dead job again. A dead job is a job that used
all its attempts.

Run `nvs queue migrate` before the first job and after each update of Novis. All three commands
use the database that `[queue] connection` names in `nvs.toml`.

`nvs queue list --state dead` prints one line for each job: the id, the attempts used and the
maximum, such as `5/5`, and the first line of the last error. It prints each control character
in the error as a code, such as `\u{1b}`, so the error cannot change your terminal.

`nvs queue retry <id>` moves the dead job back to the queue with zero attempts, so a worker runs it
again. It exits with `1` when the queue has no dead job with that id.

**Good to know:** a program can do the same with `Core\Queue::jobs` and `Core\Queue::retry`.
Both need the `queue.purge` capability, a permission that `nvs.toml` gives for each queue. The
commands need no capability, because only the person who runs the server can use them.
