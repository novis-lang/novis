How many jobs from the queue this server runs at the same time. The default is `4`.

A worker is the part of the server that takes a job from the queue and runs it. `workers` is the number
of workers, and each one runs one job at a time.

With `workers = 0`, this server adds jobs to the queue and runs none. Another server that uses the same
queue runs them. This way a web server can give its slow work to other machines. To turn the queue
off, leave out the `[queue]` block.

`nvs serve` spreads the queue workers over its CPU cores in turn. `nvs run` runs all of them on
one core.

A worker with no job checks the queue once every second. A job that this server adds starts at
once. A job that another server adds can start up to one second late.

If the database is not available, each worker tries a new connection every five seconds. It continues
with the waiting jobs when the database is back.

A program cannot change this setting. The server applies a new value while it runs, and starts or
stops workers. A worker that stops first puts its current job back in the queue.

The example prints how many workers this server runs. Then it tries to change the count, and
`Core\Config::set` returns `false`.
