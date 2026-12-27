How many queued jobs this instance works on at the same time.

A deployment often runs the same program on several instances. This setting makes them different:
some instances work on the queue, and some only add jobs to it. This way a web server can give its
slow work to other machines.

**In plain words:** `0` means "I add the work, somebody else does it". To turn the queue off, leave
out the `[queue]` block.

`nvs serve` spreads the queue workers over its CPU cores in turn. `nvs run` runs all of them on
one core.

A worker with no job checks the queue once every second. A job that this instance adds starts at
once. A job that another instance adds can start up to one second late.

If the database is not available, each worker tries a new connection every five seconds. It continues
with the waiting jobs when the database is back.

A program cannot change this setting. The server applies a new value while it runs, and starts or
stops workers. A worker that stops first puts its current job back in the queue.

The example prints how many workers this instance runs. Then it tries to change the count, and
`Core\Config::set` returns `false`.
