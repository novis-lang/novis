`backend = "memory"` is not allowed, and the server does not start with it. Another server process
could not find such a session, and a restart would delete every session.

Over HTTPS, the default name of the cookie is `__Host-nvsid`. A browser accepts a name that starts with
`__Host-` only from the host itself. So another subdomain cannot set the session cookie of your
visitors. The name is `nvsid` over plain HTTP. It is also `nvsid` when `[http.cookies]` has
`secure = false` or a `path` other than `/`. A name that you write is used without a change.

If a proxy handles HTTPS for your server, add the proxy to `trusted_proxies` in the block `[server]`.
Without that, Novis sees plain HTTP and uses the name `nvsid`.

The other settings of the cookie, such as `secure` and `same_site`, are in `[http.cookies]`.

You can change `[session]` while the server runs. The next request uses the new values.
