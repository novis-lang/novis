Changes one setting for this request.

No other request sees the change, and it ends with the request. The value is written as in a
configuration file: `512M`, `30s`, `64`.

`set` returns `true` when the change was made. It returns `false` when the change is not allowed,
and the old value stays. `Core\Config::restore` undoes the change.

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

If you write another name as text in the call, the program does not compile. If the name comes from a
variable, `set` returns `false`.

A size, a duration or a count has at most 64 bytes. Any other value has at most 16 KiB. `set`
returns `false` for a longer value.

Some values are not allowed together. If `http.cors.credentials` is `true`, `http.cors.origins`
cannot contain `*` or `null`. If `http.cookies.same_site` is `None`, `http.cookies.secure` must be
`true`. `http.cookies.path` cannot be empty or contain a `;`.

A limit has a ceiling: the highest value a request may set. It is the limit's value under
`[limits.hard]` in `nvs.toml`. If that section does not set it, the ceiling is the limit's value
under `[limits]`. A size or a time limit cannot be `0`.

A request can set `mode.default` to `development` only when the setting `mode.ceiling` allows it.
`debug.inline` and `debug.store` take only `false`.

Code in a package (a library your program installs) may only lower a `[limits]` setting.
