The script that Novis runs when a request fails, or when a program started with `nvs run` fails.

A program can register its own handler for a failure. The script runs when the program has no handler,
or when its handler fails. It also runs after an internal error. On a server, it also runs when a
request's program does not compile. It gets a report of the failure as its argument.

The script has its own memory and CPU time. So it can also report a request that used all of its
memory. `handler_reserve_memory` sets the memory, `16M` by default. `handler_reserve_time` sets the
CPU time, `5s` by default.

A server does not wait for the script before it sends the response. Each CPU core runs at most four of
these scripts at the same time. If more requests fail, or if the script fails, Novis writes the
failure to the log.

A program cannot change `handler` or these two keys. So it cannot turn off the reports of its own
failures.

The example prints the three keys and tries to change them. `Core\Config::set` returns `false` each
time.
