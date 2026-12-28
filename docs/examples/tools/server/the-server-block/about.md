The `[server]` block of `nvs.toml` sets where `nvs serve` listens, how many requests it runs and
how long it waits.

With no block, the server listens on `127.0.0.1:8000` and uses one worker
for each CPU core. `listen` is a list. An entry is an address with a port, or the path of a Unix
socket. `max_in_flight` is the number of requests that may run at the same time. One more
gets the response `503`.

Four keys limit how long the server waits for a client. `header_timeout` is the total time to send the
headers of a request. The other three are the longest pause: `body_idle_timeout` while the client sends
the body, `write_idle_timeout` while it reads the response, and `keepalive_timeout` between two
requests. You cannot turn a timeout off: `false` and `0` are errors.

After a stop, a running request has the time in `drain_timeout` to finish.

**Good to know:** a running server applies a change to this block without a restart. Only `listen`,
`socket_mode`, `workers` and `watchdog_margin` need a restart.

**The example below** reads two keys that the file sets and one key that it does not set.
