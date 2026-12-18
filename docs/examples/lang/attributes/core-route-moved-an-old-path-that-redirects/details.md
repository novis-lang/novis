A capture is a part of the path written like `{id}`. The `Location` is the current path, with each
capture copied from the old URL as it was sent.
The query string is copied too. When the program runs under a mount prefix, such as `/blog`, the
`Location` starts with it. The `Location` always starts with one `/` and has no host, so a request
cannot make it point to another site. A browser reads a `\` in a URL as a `/`. So the server does not
redirect a request whose capture has a `\`, a tab or another control character. That request gets
the same answer as a path with no route.

An old path has the same HTTP methods as its route. A `Get` route also redirects a `HEAD` request.
A request with another method is not redirected.

A route always wins over an old path. The server looks at the old paths only when no route matches
the request. `Core\Router::match` and `Core\Request::route()` never return an old path.

These are compile errors:

- `#[Core\Route\Moved]` on a method with no `#[Core\Route]` is `E1030`.
- A `#[Core\Route\Moved]` with no `from` is `E1031`.
- A `from` that is not a valid path is `E0750`.
- The captures of `from` must have the same names and forms as the current path. `{id}`, `{id?}`
  and `{id...}` are three different forms. A difference is `E1032`.
- A `from` with the same fixed segments and captures as the current path is `E1033`.
- A `from` that is the path of another route, or another old path, is `E0748`.

A signed link to an old path is redirected, but the new URL does not accept its signature. The
signature covers the old path. `Core\Router::signedRoute` throws a `RuntimeError` for it, so sign
the link again with the new path. `nvs build --openapi` does not list old paths.

An old path stays until you delete its line. Each line costs one small table row in the compiled
program. A request that matches a route does not look at the old paths.
