The `[server]` block of `nvs.toml` sets where `nvs serve` listens, how many requests it runs and
how long it waits.

Every key is optional. With no block, the server listens on `127.0.0.1:8000` and uses one worker
for each CPU core. `listen` is a list. An entry is an address with a port, or the path of a Unix
socket. `max_in_flight` is the number of requests that may run at the same time. A request over
that number gets the response `503`. So does a request when the server's memory has no room for it.

Four keys limit how long the server waits for a client. `header_timeout` is the total time to send the
headers of a request. The other three are the longest pause: `body_idle_timeout` while the client sends
the body, `write_idle_timeout` while it reads the response, and `keepalive_timeout` between two
requests. A slow upload that still sends data is not closed.

`drain_timeout` is for a stop of the server. It is the time that a running request then has to finish.
A request that needs longer is stopped. A connection with no running request closes at once. You cannot
turn a timeout off: `false` and `0` are errors.

**Good to know:** a running server applies a change to this block without a restart. Only `listen`,
`socket_mode`, `workers` and `watchdog_margin` need a restart. `watchdog_margin` is about a request
that runs past its time limit and does not stop. After this time, the server reports that the worker
of this request does not respond.

**The example below** reads two keys that the file sets and one key that it does not set.
