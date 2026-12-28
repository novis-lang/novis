Registers a function that runs when a resource limit stops your program.

A limit stops the program when it uses too much memory or too much CPU time. The `wall_time` limit
stops a program that runs too long, and it also counts the time the program waits. You set the limits
under `[limits]` in `nvs.toml`.

A `catch` block cannot catch such a stop. The registered function is the only code that still runs.
It gets an array whose `limit` key names the limit, for example `memory` or `cpu_time`. It runs once.
After it returns, the program ends.

Novis reserves a small amount of memory and time for this function, so it can still print or log a
message. Keep the function short. It is stopped if it throws an error or needs more than that amount.

**Good to know:** only one function is registered. A second call replaces the first one.

**The examples below** show the name of the limit and a function that ignores the array. The last one
prints a short message for the person who started a big job.
