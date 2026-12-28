Changes one setting for this request.

No other request sees the change, and it ends with the request. `set` returns `true` when the change
was made. It returns `false` when the change is not allowed, and the old value stays.
`Core\Config::restore` undoes the change.

A request may change only these settings:

- `[mode]`: `default`
- `[limits]`: `memory`, `cpu_time`, `wall_time`, `max_output`, `request_body`, `upload_total`, `max_multipart_parts`, `max_tasks`, `max_regex_steps`
- `[log]`: `format`, `level`
- `[errors]`: `deprecated`
- `[deferred]`: `deadline`
- `[debug]`: `inline`, `store`
- `[http.headers]`: `content_type_options`, `frame_ancestors`, `referrer_policy`, `hsts`, `hsts_subdomains`, `content_security_policy`, `permissions_policy`
- `[http.cors]`: `origins`, `expose`, `credentials`
- `[http.cookies]`: `secure`, `http_only`, `same_site`, `path`
- `[http.client]`: `connect_timeout`, `deadline`, `max_redirects`, `idle`, `max_duration`
- `[http.client.socket]`: `max_message`, `send_timeout`

If you write another name as text in the call, the program does not compile.

Some values are not allowed together. If `http.cors.credentials` is `true`, `http.cors.origins`
cannot contain `*` or `null`. If `http.cookies.same_site` is `None`, `http.cookies.secure` must be
`true`.

A request cannot set a limit above its value in `[limits.hard]`. It can set `mode.default` to
`development` only when `mode.ceiling` allows it. Code in a package (a library your program
installs) may only lower a `[limits]` setting.
