The report goes to the error output, and the normal output does not get it. By default the report is
one line of JSON. `msg` is the message, `fields.class` is the error class, and `nodes` has one entry
for each function with `function`, `file` and `line`. The last entry is `<script>`, the top level of
the file.

With `format = "text"` in the `[log]` table of `nvs.toml`, the report is text. The first line is
`[error]` and the message. The next line is the class. Then each function gets one line, such as
`#0 Repo::get() at main.nvs:4`.

When you throw an error class of your own, such as `BadInput`, the report has the name of that class.

A message longer than 16 KiB is cut in the report, and the report says how many bytes are left out.
When the program has almost reached its `memory` limit, the report also leaves out the long properties
of your error.

The report does not have the error in `previous`. To see the cause, catch the error and print
`$e->previous?->message` yourself.

When the error is thrown inside a `try` with a `finally` block, that block still runs before the program
ends. What it prints goes to the normal output.

The exit status is 1 for every uncaught throw.
