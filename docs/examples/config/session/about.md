Sets where `Core\Session` saves its data, how long it keeps it, and the name of the session cookie.

A session is the data your program keeps for one visitor, such as a login. The browser gets a cookie
with the id of the session, and the data stays on the server.

| Key | What it sets | Default |
|---|---|---|
| `backend` | where sessions are saved: `"db"` or `"shared"` | `"db"` |
| `short_lived` | how long a short-lived value is kept after the last use | `"2h"` |
| `long_lived` | how long a long-lived value is kept after the last use | `"180d"` |
| `cookie` | the name of the session cookie | `__Host-nvsid` or `nvsid` |

`"db"` is a SQLite file that all server processes on this machine use. `"shared"` is the store of
`[cache.shared]`, for an application on several machines.

`Core\Session::setShortLived` saves a short-lived value, such as a login. It also ends when the browser
closes. `setLongLived` saves a long-lived value, such as a language.

A program cannot change a setting in `[session]`. If you change `backend`, every visitor is logged out.
