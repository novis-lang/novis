`nvs update-check` checks whether a newer version of Novis is released. It prints the version you
run and the latest released version, one line for each step. It reads the latest release from
GitHub. `NVS_UPDATE_URL` replaces that address. The request has no data about your computer or
about how you use Novis.

The command also deletes the folder `telemetry` in the data folder, if it exists. Version 0.0.6
counted there how often you used each command, and no later version reads it.

The command always exits with status `0`, also when it cannot connect. A script uses `--json` and
reads the fields `update_available` and `error`.

**Good to know:** the example sets `NVS_UPDATE_URL` to a port on your own computer where nothing
listens. It does not connect to GitHub, so its last line says that the release could not be read.
