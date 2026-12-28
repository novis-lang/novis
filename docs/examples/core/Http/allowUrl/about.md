Checks a URL before your program sends a request to it.

A URL that comes from a user is `tainted`, which means that it is text from outside your program.
The request methods of `Core\Http\Client`, such as `Core\Http\Client::get`, do not accept it.
`Core\Http::allowUrl` checks the URL and returns a `Core\Http\Target`. You give this value to a
request method in place of the URL.

The check has three parts:

- The scheme must be `http`, `https`, `ws` or `wss`.
- Any public host is allowed, unless `net.connect` in `[capabilities.net]` in `nvs.toml` lists the
  allowed hosts.
- The host's addresses must not be inside your own network, unless `net.internal` in the same
  section lists them.

These addresses are inside your own network:

- A private address belongs to a local network, such as `10.0.0.12`.
- A link-local address works only between directly connected computers, such as `169.254.1.1`.
- A loopback address is the computer that runs your program, such as `127.0.0.1`. If `net.internal`
  is not set, loopback is allowed from the command line and in development mode.

The `Core\Http\Target` keeps the addresses that were checked, and the request connects to one of
them. The host name is not looked up a second time.

You can pass a target to a script that you start with `spawn script`. If `net.connect` is not allowed
in that script, a request with the target throws a `RuntimeError`.

**Good to know:** a refused URL throws a `RuntimeError`. The examples show one allowed URL, four
refused URLs, and webhook URLs that customers save.
