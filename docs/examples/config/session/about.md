Sets where `Core\Session` saves its data, how long it keeps the data, and the name of the session cookie.

A session is the data your program keeps for one visitor, such as a login. The browser gets a cookie
with the id of the session, and the data stays on the server. You do not need to write `[session]`,
because each key has a default.

| Key | What it sets | Default |
|---|---|---|
| `backend` | where sessions are saved: `"db"` or `"shared"` | `"db"` |
| `short_lived` | how long a short-lived value is kept after the last use of the session | `"2h"` |
| `long_lived` | how long a long-lived value is kept after the last use of the session | `"180d"` |
| `cookie` | the name of the session cookie | `__Host-nvsid` or `nvsid` |

**Where sessions are saved.** `"db"` is a SQLite file in the data folder. Every server process on this
machine uses the same file. `"shared"` is the store of `[cache.shared]`. Use it when your application
runs on several machines. `"memory"` is not allowed, and the server does not start with it. Another
server process could not find such a session, and a restart would delete every session.

**How long a value is kept.** `Core\Session::setShortLived` saves a short-lived value, such as a login.
It ends after the time in `short_lived`, or earlier when the browser closes. `setLongLived` saves a long-lived value, such as a language.
It is still there after the browser closes.

**The name of the cookie.** Over HTTPS, the default name is `__Host-nvsid`. A browser accepts a name that
starts with `__Host-` only from the host itself. So another subdomain cannot set the session cookie of
your visitors. The name is `nvsid` over plain HTTP, and when `[http.cookies]` has `secure = false` or a
`path` other than `/`. A name that you write is used without a change.

If a proxy handles HTTPS for your server, add the proxy to `trusted_proxies` in the block `[server]`. Without that, Novis sees
plain HTTP and uses the name `nvsid`.

The other settings of the cookie, such as `secure` and `same_site`, are in `[http.cookies]`.

A program cannot change a setting in `[session]`. You can change the block while the server runs, and the
next request uses the new values. A new `backend` starts with no sessions, so every visitor is logged
out.

The example prints the settings and tries to change three of them. `Core\Config::set` returns `false`
each time.
