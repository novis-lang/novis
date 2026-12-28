`nvs serve` starts a web server. For each HTTP request, it runs your program from its first line.

`nvs serve app.nvs` serves one file at `/`. Without a file, it uses the `[[server.mount]]`
blocks of `nvs.toml`. Each block sets which file runs for a URL path or a host. The server listens on
`127.0.0.1:8000`, or on the address that `--listen`, `--port` or `[server] listen` sets.

The server compiles every file when it starts. A request to a file with a compile error gets the status
`500`. When no file compiles, the server does not start.

The server uses all CPU cores. When `nvs.toml` has a `[queue]` block, the cores also run
the background jobs of the queue.

Each request has its own memory. Variables do not keep their values between requests. Put data that
must last into a session, a cache or a database.

**Good to know:** the server does no TLS and no compression. In production, a proxy does both.

**The example below** reads a request's path and one header. Then it changes a static variable.
That variable starts at 0 again in every request.
