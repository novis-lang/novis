`[limits]` sets the limits that each request starts with. `[limits.hard]` sets the highest value
that a request may raise each limit to, with `Core\Config::set`.

The main keys are `memory`, `cpu_time`, `wall_time`, `max_tasks` and `max_output`. `max_tasks` is how
many tasks may run at the same time. `max_output` is the size of the response. `cpu_time` counts only computing time. `wall_time` counts waiting too. When
`[limits.hard]` does not set a key, a program can lower that limit but cannot raise it. There is one
exception: a program you start from the command line may raise its `memory` limit to any value, unless
`[limits.hard]` sets `memory`.

By default, `memory` is `128M` and a request has `30s` of `cpu_time`. `nvs run` and `nvs test` have
no `cpu_time` limit unless you set one. In `nvs.toml`, the value `false` removes a limit, such as
`cpu_time = false`.

In `nvs.toml`, the value `0` is an error for `memory`, `max_output`, `cpu_time` and `wall_time`. It is
also an error for `request_body` and `upload_total`, the largest request body and the largest upload.
In a program, `Core\Config::set` with `0` for one of these keys changes nothing and returns `false`.

When a request goes over one of the main limits, Novis stops it. This is not an exception, so `catch` does not catch
it. The function given to `Core\Fatal::onLimit` runs, and `nvs run` exits with status `1`.

**Good to know:** `nvs run` stops a program at these limits too.
