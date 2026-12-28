`nvs debug` collects records of your requests and program runs in one database, and shows them in the
debug viewer.

With `[debug] store = true` in `nvs.toml`, Novis writes a record of each request. It also writes one for
each run of `nvs run` and `nvs test`. The records go to files in the data folder, which is `.nvsdata`
next to the `nvs` program. `nvs debug` saves them in `debug/index.sqlite` and deletes the files.

In development mode, `nvs serve` starts `nvs debug` when `store` is on, and stops it with the server.
A production server does this only when `nvs.toml` has the block `[debug.remote]`. Otherwise, start `nvs debug`
yourself.

When it starts, `nvs debug` prints the address of the debug viewer. Run `nvs debug open` to open the
viewer and sign your browser in.

`--once` reads the files that are ready, deletes old records, and exits. `--tail <file>` also reads
a log file, and each line that is added to it later. Set `[log] format = "json"` for that log.

Only one `nvs debug` runs for a data folder. A second one prints an error and exits with status `1`.
