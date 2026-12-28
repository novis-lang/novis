`[limits]` sets the limits that each request starts with. `[limits.hard]` sets the highest value
that a request may raise each limit to, with `Core\Config::set`.

The five main limits are `memory`, `cpu_time`, `wall_time`, `max_tasks` and `max_output`. `max_tasks` is
how many tasks may run at the same time. `max_output` is the size of the response. `cpu_time` counts
only computing time. `wall_time` counts waiting too.

When `[limits.hard]` does not set a key, a program can lower that limit but cannot raise it. One
exception is `memory` in a program you start from the command line.

By default, `memory` is `128M` and a request has `30s` of `cpu_time`. `nvs run` and `nvs test` have
no `cpu_time` limit unless you set one. In `nvs.toml`, the value `false` removes a limit, such as
`cpu_time = false`. The value `0` is an error for a size or a time.

When a request goes over one of the five main limits, Novis stops it. This is not an exception, so
`catch` does not catch it. The function given to `Core\Fatal::onLimit` runs.

**Good to know:** `nvs run` stops a program at these limits too, and exits with status `1`.
