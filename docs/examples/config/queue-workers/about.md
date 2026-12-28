How many jobs from the queue this server runs at the same time. The default is `4`.

A worker is the part of the server that takes a job from the queue and runs it. `workers` is the number
of workers, and each one runs one job at a time.

With `workers = 0`, this server adds jobs to the queue and runs none. Another server that uses the same
queue runs them. To turn the queue off, leave out the `[queue]` block.

`nvs serve` spreads the workers over its CPU cores. `nvs run` runs all of them on one core.

A worker with no job checks the queue once every second. So a job that another server adds can start
up to one second late.

If the database is not available, each worker tries a new connection every five seconds.

A program cannot change this setting. If you change it in `nvs.toml` while the server runs, the
server starts or stops workers. A worker finishes its current job before it stops.

The example prints the number of workers and tries to change it. `Core\Config::set` returns `false`.
