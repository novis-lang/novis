Lists the debug probes that a program may turn on. A probe records what a program does while it
runs.

There are four probes:

- `coverage` counts how many times each line ran.
- `branch` counts which way each `if` went.
- `trace` writes a line for each call, with `Core\Debug::startTrace`.
- `profile` times each call, with `Core\Debug::startProfile`.

The default is no probe, the same as `mode = []`. A program cannot change this setting. A call to
start a probe that the list does not name throws a `RuntimeError`.

`nvs run` and `nvs test` accept any of the four probes. A server accepts only `coverage`. It also
needs `[mode] default = "development"`. With any other probe, the server does not start, and the
error says why. So a production server must set `mode = []`, or leave `mode` out.

With `[debug] store` on, `nvs debug` opens a web page that shows the coverage of each request. The
page colors each line by how many times it ran.
