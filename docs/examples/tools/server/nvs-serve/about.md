`nvs serve` starts a web server that runs your program one time for each HTTP request.

`nvs serve app.nvs` serves one file at `/`. Without a file, it serves what the `[[server.mount]]`
blocks of `nvs.toml` name. The server listens on `127.0.0.1:8000`, or on the address that
`--listen`, `--port` or `[server] listen` sets. It compiles every file at the start. A file with a
compile error never runs. Each request to that file gets the status `500` until you fix the file.
When no file compiles, the server does not start. Development and production use the same command.

The server shares new connections between all CPU cores. The `[queue]` workers run background jobs,
and the server shares them between all CPU cores too.

Each request starts the program at its first line, with its own memory. Variables do not keep their
values between requests. Data that must last after the request ends goes into a session, a cache or
a database.

If no request used a program for some time, the server deletes its compiled code. The next request
to that program compiles it again. Other requests keep running during that compile.

**The example below** reads a request's path and one header. It then adds 1 to a static variable.
That variable is 0 at the start of every request.
