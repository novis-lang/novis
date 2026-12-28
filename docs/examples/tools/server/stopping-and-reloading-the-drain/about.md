When the server is told to stop, it first finishes the work it has. This is called the drain.

A stop is `Ctrl-C`, `nvs service stop` or a stop from the service manager. From that moment the
server accepts no new connection. A request that is running may take up to
`[server] drain_timeout` to finish. A request that needs longer is stopped. Its connection closes when
the request ends. A connection with no work closes at once. A WebSocket client gets the close
code `going away`, so it can connect again. When every connection is closed, the server exits.

A program reads the state with `Core\Server::isDraining()`, which returns `true` after the stop.
A long request can test it and end early.

**Good to know:** when you save a configuration file, the server reads it again. It then closes the
open connections in the same way, after their requests end. The server still accepts new connections, and
`Core\Server::isDraining()` still returns `false`.

**The example below** shows a loop that tests `Core\Server::isDraining()` before each step.
