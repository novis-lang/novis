Gives the value of one setting for this request.

The name is the dotted name a configuration file uses, such as `log.level`. Six settings of the
`[limits]` group also have a short name: `memory`, `cpu_time`, `wall_time`, `max_tasks`, `max_output`
and `max_regex_steps`. For example, `memory` is the same setting as `limits.memory`. The value is always text, written the way the configuration file
writes it, so a number comes back as `"64"` and a yes-or-no setting as `"true"`. A setting your
program changed with `Core\Config::set` comes back with the new value.

A setting the configuration file does not write gives its built-in default. `memory` gives `"128M"`,
and `max_regex_steps` gives `"1000000"`.

**Good to know:** the result is `null` for a setting that has no default, such as `wall_time`. It is
also `null` for the name of a group, such as `limits`, and for a setting whose value is a list.

A secret setting, such as `db.main.password`, gives a `?secret string`. Your program cannot print it.
Write the name of such a setting directly in the call, as in
`Core\Config::get('db.main.password')`. If the name is in a variable, the call throws a `LogicError`.
