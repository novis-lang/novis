Checks a URL before your program sends a request to it.

A URL that comes from a user is `tainted`, which means that it is text from outside your program.
The methods of `Core\Http\Client`, such as `get`, do not accept it. `Core\Http::allowUrl` checks the
URL and returns a `Core\Http\Target`. You give this value to the method in place of the URL.

The check has three parts:

- The scheme must be `http`, `https`, `ws` or `wss`.
- If the `connect` line under `[capabilities.net]` in `nvs.toml` is set, it must list the host.
- The host's addresses must be public. This computer (`127.0.0.1`) and a local network
  (`10.0.0.12`) are not allowed. The `internal` line in the same section lists the exceptions.
  Without it, `127.0.0.1` is allowed from the command line and in development mode.

The request connects only to the addresses that were checked. The host name is not looked up again.
A script that you start with `spawn script` can use a target only if it may connect to that host.

**Good to know:** a URL that is not allowed throws a `RuntimeError`. A slow name lookup throws a
`TimeoutError`.
