Adds a job that a worker runs later, so a request does not have to wait for slow work.

A job is a Novis file and the data it receives. `push` saves the file's path and the data as one row in a database, and returns an id for the job. The setting `[queue] connection` in `nvs.toml` names that database. A worker is the part of `nvs` that takes the row and runs the file. When you call `push` inside a transaction on that database, the job is saved only if the transaction commits.

**Good to know:** a job can run more than once, for example after a worker stops in the middle. Write jobs that are safe to run twice.

The job reads its data with `Core\Script::arguments()`. Every string in that data is `tainted`, which means it came from outside the program. Check it before you use it in SQL or as a file path. A `secret` value, such as a password, cannot be pushed. Convert a `class<T>` value (a class name) with `as string` before the call.

**The examples below** add one job, add a job only once, and save a job together with an order.
