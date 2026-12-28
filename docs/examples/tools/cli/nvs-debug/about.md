`nvs debug` reads the debug records of your requests and runs into one database.

With `[debug] store = true` in `nvs.toml`, Novis writes a record of each request, `nvs run` and
`nvs test`. The records go to files in `debug/spool` in the data folder. `nvs debug` saves the
records of each file in `debug/index.sqlite` and deletes the file. When it starts, it reads the
files that were written while it was not running.

In development mode, `nvs serve` starts `nvs debug` when `store` is on, and stops it with the server.
A production server starts it only when `nvs.toml` has the block `[debug.remote]`. Without it,
start `nvs debug` yourself.

When it starts, `nvs debug` prints the address of the debug viewer. On `127.0.0.1`, the address has
no token. Run `nvs debug open` to open it in your browser.

`--once` reads the files that are ready, deletes old records, and exits. `--tail <file>` also reads
a log file, and each line that is added to it later. Set `[log] format = "json"` for that log.
`nvs debug` never changes the file.

Only one `nvs debug` runs for a data folder. A second one prints an error and exits with status `1`.
