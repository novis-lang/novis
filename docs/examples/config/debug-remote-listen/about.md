The address where developers connect to read this server's debug records: an IP address and a port.

There is no default port. When `[debug.remote]` lists a key, you must write `listen`, such as
`"0.0.0.0:7443"`. The port cannot be `0`. The server opens the address once, when it starts, so a
change needs a restart.

The application's own port cannot be used, so `listen = "app"` is not allowed. A host may allow
only port 443. In that case, a proxy on port 443 can send the debug connections to `listen`. When
a connection starts, the developer's viewer sends the name `nvs-debug/1`. The proxy can read this
name without decrypting the connection. It then sends the connection to this address.

**Good to know:** a connection without a listed key ends before the server reads a request. A
program can read this address, but it cannot change it.
