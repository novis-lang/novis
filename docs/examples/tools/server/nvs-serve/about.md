`nvs serve` starts a web server. For each HTTP request, it runs your program from its first line.

`nvs serve app.nvs` serves one file at `/`. Without a file, it uses the `[[server.mount]]`
blocks of `nvs.toml`. Each block sets which file runs for a URL path or a host. The server listens on `127.0.0.1:8000`, or on the address that
`--listen`, `--port` or `[server] listen` sets. It compiles every file when it starts. A request to a
file with a compile error gets the status `500`. When no file compiles, the server does not start.

The server uses all CPU cores for requests. When `nvs.toml` has a `[queue]` block, the cores also run
the background jobs of the queue.

On Linux and macOS, the system limits how many files and connections a process may have open. This limit
has two values. The soft limit is the one in use, and the hard limit is the highest value it may get.
When the server starts, it raises its soft limit to the hard limit. On macOS, it raises the soft limit
to 10,240 at most.

Each request has its own memory. Variables do not keep their values between requests. Put data that
must last into a session, a cache or a database.

When no request has used a program for some time, the server deletes the program's compiled code.
The next request compiles it again. Requests to other programs keep running during that compile.

**The example below** reads a request's path and one header. It then adds 1 to a static variable.
A static variable starts at 0 again in every request.
