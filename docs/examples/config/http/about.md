`[http]` configures every response the server sends. It sets the security headers, the response to
a cross-origin call, the defaults of every cookie, and how much an error page shows. A cross-origin
call is a call from a web page on another site. CORS (Cross-Origin Resource Sharing) is the set of
headers that allows such a call.

If you do not write `[http]`, the defaults are safe. The security headers are on. Cross-origin calls are
not allowed until you name the allowed origins. Cookies are `Secure`, `HttpOnly` and `SameSite=Lax`.
In production mode, an error page says only that something went wrong. In development mode, it shows
the error.

Some values are not allowed together, and the server does not start with them. If `credentials` in
`[http.cors]` is `true`, `origins` cannot contain `*` or `null`. A page of any website can make the
browser send `Origin: null`, so `null` does not name one website. In `[http.cookies]`, `path` cannot be
empty or contain a `;`.

A program may change most of these values with `Core\Config::set`. The change applies only to the
response of the request it is handling. The next request uses the values from the file again.

The page of `Core\Config::set` lists the settings a program may change. `Core\Config::set`
returns `false` for every other setting, such as these:

- `http.csrf_key` and `http.csrf_key_file`, the key that signs cross-site request tokens.
- `http.errors.detail`. The server uses only the value from the file for an error page.
- `http.cors.methods`, `http.cors.headers` and `http.cors.max_age`. Before some cross-origin calls, the
  browser sends a preflight request, which asks the server whether the call is allowed. Only the
  response to a preflight request uses these three settings. The server sends that response without
  running your program.
